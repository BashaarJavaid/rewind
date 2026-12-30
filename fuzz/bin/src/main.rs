//! Fuzzes a target on a Virtax machine, and says how fast: with `rewind`, on one machine that is put back after each
//! input; with `stock`, the baseline, on a new machine from a point for each, by the installed Virtax's API; with
//! `worker`, on one machine that is put back after each input, by that API too.

use std::cell::RefCell;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, SystemTime};

use clap::{Args, Parser};
use fuzz_core::{Config, Executor, Fuzzer, Outcome, Stats, Verdict};
use fuzz_exec::{Files, LONGEST, Rewinder, Stock, Worker};

#[derive(Parser)]
enum Flags {
    /// One machine, rewound after each input.
    Rewind {
        #[command(flatten)]
        campaign: Campaign,
        #[command(flatten)]
        files: Files,
        /// Check one rewind in so many with the oracle, and stop at one that is not exact; 0 for none.
        #[arg(long, default_value_t = 1000)]
        check: u64,
    },
    /// The baseline: a new machine from a point for each input. With no feedback, as it runs several at a time.
    Stock {
        #[command(flatten)]
        campaign: Campaign,
        /// What the target's build left, with `stock-harness.patch` in its harness.
        #[arg(long)]
        target: PathBuf,
        /// The disk, of an image, that the first machine gets a copy of.
        #[arg(long)]
        image: String,
        /// How many machines are started, and how many inputs run, at a time.
        #[arg(long, default_value_t = 16)]
        parallel: usize,
        /// How many machines start, wait, run an input or are being removed at most, and how many wait when the clock
        /// starts.
        #[arg(long, default_value_t = 32)]
        machines: usize,
    },
    /// One machine of the installed Virtax, the patched one, rewound after each input through its public API.
    Worker {
        #[command(flatten)]
        campaign: Campaign,
        /// As for `stock`.
        #[arg(long)]
        target: PathBuf,
        #[arg(long)]
        image: String,
        /// As for `rewind`.
        #[arg(long, default_value_t = 1000)]
        check: u64,
    },
}

#[derive(Args)]
struct Campaign {
    /// Where the corpus and the crashes go. A new directory each time.
    #[arg(long)]
    dir: PathBuf,
    /// Directories of seeds: a target's, or the `corpus` of a campaign before.
    #[arg(long, required = true)]
    seeds: Vec<PathBuf>,
    /// The campaign's random numbers.
    #[arg(long, default_value_t = 1)]
    seed: u64,
    /// Mutate the seeds alone, whatever the coverage says: the same inputs in the same order on any machine.
    #[arg(long)]
    blind: bool,
    /// Milliseconds of the host's time without an answer after which an input hangs. A crash is told once its report is
    /// written, which takes AddressSanitizer 0.6 s in Valkey: a shorter budget makes hangs of crashes.
    #[arg(long, default_value_t = 5000)]
    budget_ms: u64,
    /// End after so many inputs, the seeds among them.
    #[arg(long, default_value_t = u64::MAX)]
    inputs: u64,
    /// End after so many seconds.
    #[arg(long, default_value_t = u64::MAX)]
    seconds: u64,
    /// Begin at this second since 1970, with everything ready: for machines that are to run at the same time.
    #[arg(long)]
    at: Option<u64>,
    /// End at the first crash.
    #[arg(long)]
    until_crash: bool,
}

type Failure = Box<dyn std::error::Error>;

/// Every file of the seeds' directories but a corpus's index.
fn seeds(from: &[PathBuf]) -> io::Result<Vec<Vec<u8>>> {
    let mut files = Vec::new();
    for directory in from {
        for entry in std::fs::read_dir(directory)? {
            files.push(entry?.path());
        }
    }
    files.retain(|file| file.file_name().is_some_and(|name| name != "index.tsv"));
    files.sort();
    files.iter().map(std::fs::read).collect()
}

/// An executor that a campaign can be told about.
trait Told: Executor {
    /// The medians of each phase since it was last asked.
    fn recent(&mut self) -> String;
    /// Why no further input can be run.
    fn stopped(&self) -> Option<&str> {
        None
    }
}

impl Told for Rewinder {
    fn recent(&mut self) -> String {
        self.phases.recent()
    }

    fn stopped(&self) -> Option<&str> {
        self.stopped.as_deref()
    }
}

impl Told for Worker {
    fn recent(&mut self) -> String {
        self.phases.recent()
    }

    fn stopped(&self) -> Option<&str> {
        self.stopped.as_deref()
    }
}

impl Told for Stock {
    fn recent(&mut self) -> String {
        self.phases().recent()
    }
}

/// The executor, shared by the loop, which runs inputs, the stats line, which adds the phases, and the question whether
/// to go on.
struct Shared<'a, E>(&'a RefCell<E>, Vec<u8>);

impl<E: Told> Executor for Shared<'_, E> {
    fn run(&mut self, input: &[u8]) -> Outcome<'_> {
        let mut executor = self.0.borrow_mut();
        let Outcome {
            coverage,
            verdict,
            micros,
        } = executor.run(input);
        self.1.clear();
        self.1.extend_from_slice(coverage);
        Outcome {
            coverage: &self.1,
            verdict,
            micros,
        }
    }
}

struct Lines<'a, E>(&'a RefCell<E>);

impl<E: Told> Write for Lines<'_, E> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut out = io::stdout().lock();
        match bytes.split_last() {
            Some((b'\n', line)) => {
                out.write_all(line)?;
                writeln!(out, " | median us:{}", self.0.borrow_mut().recent())?;
            }
            _ => out.write_all(bytes)?,
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        io::stdout().flush()
    }
}

fn fuzz<E: Told>(
    campaign: &Campaign,
    blind: bool,
    executor: &RefCell<E>,
) -> Result<Stats, Failure> {
    let config = Config {
        seed: campaign.seed,
        max_len: LONGEST,
        feedback: !blind,
    };
    let seeds = seeds(&campaign.seeds)?;
    if let Some(at) = campaign.at {
        let at = SystemTime::UNIX_EPOCH + Duration::from_secs(at);
        std::thread::sleep(at.duration_since(SystemTime::now())?);
    }
    let stopped = || executor.borrow().stopped().is_some();
    let mut fuzzer = Fuzzer::new(config, &campaign.dir)?;
    let mut inputs = Shared(executor, Vec::new());
    for seed in &seeds {
        if !stopped() && fuzzer.stats().elapsed.as_secs() < campaign.seconds {
            fuzzer.add_seed(&mut inputs, seed)?;
        }
    }
    fuzzer.run(
        &mut inputs,
        |stats| {
            stopped()
                || stats.executions >= campaign.inputs
                || stats.elapsed.as_secs() >= campaign.seconds
                || campaign.until_crash && stats.crashes != 0
        },
        &mut Lines(executor),
    )?;
    let stats = fuzzer.stats();
    println!("total: {stats}");
    for (key, crash) in fuzzer.crashes() {
        println!("crash, first at execution {}: {key}", crash.first_execution);
    }
    Ok(stats)
}

/// Writes down the inputs that a blind campaign runs. Each opens a new edge, as each seed of a target does: the turn
/// that an entry of the corpus gets depends on it.
struct Record {
    inputs: Vec<Vec<u8>>,
    coverage: Vec<u8>,
}

impl Executor for Record {
    fn run(&mut self, input: &[u8]) -> Outcome<'_> {
        self.coverage.fill(0);
        let edge = self.inputs.len() % self.coverage.len();
        self.coverage[edge] = 1;
        self.inputs.push(input.to_vec());
        Outcome {
            coverage: &self.coverage,
            verdict: Verdict::Ok,
            micros: 0,
        }
    }
}

/// The first `count` inputs of a blind campaign. A seed that crashes, hangs or opens no new edge changes what follows:
/// then the executor finds an input that it was not told of, and ends.
fn ahead(campaign: &Campaign, count: usize, at: &Path) -> Result<Vec<Vec<u8>>, Failure> {
    let config = Config {
        seed: campaign.seed,
        max_len: LONGEST,
        feedback: false,
    };
    let mut record = Record {
        inputs: Vec::new(),
        coverage: vec![0; 4096],
    };
    let mut fuzzer = Fuzzer::new(config, at)?;
    for seed in seeds(&campaign.seeds)? {
        fuzzer.add_seed(&mut record, &seed)?;
    }
    while record.inputs.len() < count {
        fuzzer.step(&mut record)?;
    }
    Ok(record.inputs)
}

fn main() -> Result<ExitCode, Failure> {
    match Flags::parse() {
        Flags::Rewind {
            campaign,
            files,
            check,
        } => {
            let budget = Duration::from_millis(campaign.budget_ms);
            let faults = campaign.dir.join("crashes");
            let executor = RefCell::new(Rewinder::new(&files, budget, check, &faults)?);
            fuzz(&campaign, campaign.blind, &executor)?;
            let executor = executor.into_inner();
            println!("{}", executor.phases);
            if check != 0 {
                println!("{}", executor.oracle());
            }
            // Said first: the end of a machine that stands still takes a while.
            let stopped = executor.stopped.clone();
            if let Some(why) = &stopped {
                println!("STOPPED at {why}");
            }
            executor.end();
            if stopped.is_some() {
                return Ok(ExitCode::FAILURE);
            }
        }
        Flags::Stock {
            mut campaign,
            target,
            image,
            parallel,
            machines,
        } => {
            // More than any host runs: some hundreds a second.
            let count = campaign.inputs.min(campaign.seconds.saturating_mul(1000));
            let count = usize::try_from(count.min(1_000_000))?;
            // No input is told ahead after these.
            campaign.inputs = count as u64;
            let budget = Duration::from_millis(campaign.budget_ms);
            let at = tempfile::tempdir()?;
            let inputs = ahead(&campaign, count, at.path())?;
            let executor = Stock::new(&image, &target, inputs, budget, parallel, machines)?;
            println!("baseline: {machines} machines wait, {parallel} at a time");
            let executor = RefCell::new(executor);
            let stats = fuzz(&campaign, true, &executor)?;
            let executor = executor.into_inner();
            println!("{}", executor.phases());
            let (done, time) = (executor.done(), stats.elapsed.as_secs_f64());
            println!(
                "baseline: {done} inputs in {time:.1} s, those done before their turn too: {:.1} a second; {} failures",
                done as f64 / time,
                executor.failures()
            );
            executor.end()?;
        }
        Flags::Worker {
            campaign,
            target,
            image,
            check,
        } => {
            let budget = Duration::from_millis(campaign.budget_ms);
            let executor = RefCell::new(Worker::new(&image, &target, budget, check)?);
            fuzz(&campaign, campaign.blind, &executor)?;
            let executor = executor.into_inner();
            println!("{}", executor.phases);
            if check != 0 {
                println!("{}", executor.oracle());
            }
            // As above.
            let stopped = executor.stopped.clone();
            if let Some(why) = &stopped {
                println!("STOPPED at {why}");
            }
            executor.end()?;
            if stopped.is_some() {
                return Ok(ExitCode::FAILURE);
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}
