use std::collections::BTreeMap;
use std::fmt;
use std::io::{self, Write};
use std::path::Path;
use std::time::{Duration, Instant};

use crate::corpus::{Corpus, Origin};
use crate::coverage::Coverage;
use crate::mutate::havoc;
use crate::rng::Rng;
use crate::triage::{CrashGroup, Triage};
use crate::{Executor, Verdict};

/// Mutations an entry gets each time the queue comes round to it. One that
/// opened a new edge gets more than one that only changed a hit count: there
/// are many of the second kind, and they rarely lead further.
const EDGE_TURN: u32 = 128;
const COUNT_TURN: u32 = 8;

pub struct Config {
    /// The same seed, seed inputs and target behaviour give the same campaign.
    pub seed: u64,
    /// The size of the target's input buffer.
    pub max_len: usize,
    /// Keep inputs that show new coverage. Off is the negative control: the
    /// seeds are mutated blindly.
    pub feedback: bool,
}

pub struct Fuzzer {
    config: Config,
    rng: Rng,
    corpus: Corpus,
    crashes: Triage,
    coverage: Coverage,
    /// The entry being mutated and how many inputs its turn has left.
    current: usize,
    left: u32,
    input: Vec<u8>,
    started: Instant,
    executions: u64,
    hangs: u64,
}

/// Displayed, this is the stats line.
#[derive(Clone, Debug)]
pub struct Stats {
    pub elapsed: Duration,
    pub executions: u64,
    /// Since the previous stats line, or since the start.
    pub per_second: f64,
    pub corpus: usize,
    pub edges: usize,
    /// Distinct crash keys.
    pub crashes: usize,
    /// Executions that hung.
    pub hangs: u64,
}

impl fmt::Display for Stats {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "time={:.1}s execs={} execs/s={:.0} corpus={} edges={} crashes={} hangs={}",
            self.elapsed.as_secs_f64(),
            self.executions,
            self.per_second,
            self.corpus,
            self.edges,
            self.crashes,
            self.hangs
        )
    }
}

impl Fuzzer {
    /// Starts a campaign that keeps its files in `dir/corpus` and `dir/crashes`.
    pub fn new(config: Config, dir: &Path) -> io::Result<Self> {
        Ok(Self {
            rng: Rng::new(config.seed),
            config,
            corpus: Corpus::create(&dir.join("corpus"))?,
            crashes: Triage::create(&dir.join("crashes"))?,
            coverage: Coverage::default(),
            current: 0,
            left: 0,
            input: Vec::new(),
            started: Instant::now(),
            executions: 0,
            hangs: 0,
        })
    }

    /// Runs a seed input and keeps it even if it shows nothing new.
    pub fn add_seed(&mut self, executor: &mut impl Executor, seed: &[u8]) -> io::Result<()> {
        if seed.len() > self.config.max_len {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "a seed of {} bytes does not fit in {}",
                    seed.len(),
                    self.config.max_len
                ),
            ));
        }
        self.input.clear();
        self.input.extend_from_slice(seed);
        self.execute(executor, None, true)
    }

    /// Mutates one input and runs it.
    pub fn step(&mut self, executor: &mut impl Executor) -> io::Result<()> {
        let count = self.corpus.entries().len();
        self.input.clear();
        // With no seeds, or only seeds that crash, start from nothing.
        if count == 0 {
            havoc(&mut self.rng, &mut self.input, &[], self.config.max_len);
            return self.execute(executor, None, false);
        }

        if self.left == 0 {
            self.current = (self.current + 1) % count;
            self.left = match self.corpus.entries()[self.current].new_edges {
                0 => COUNT_TURN,
                _ => EDGE_TURN,
            };
        }
        self.left -= 1;

        let other = self.rng.below(count);
        let entries = self.corpus.entries();
        self.input.extend_from_slice(&entries[self.current].input);
        havoc(
            &mut self.rng,
            &mut self.input,
            &entries[other].input,
            self.config.max_len,
        );
        self.execute(executor, Some(self.current), false)
    }

    /// Runs inputs until `done` returns true, writing a stats line to `out`
    /// once a second.
    pub fn run(
        &mut self,
        executor: &mut impl Executor,
        done: impl Fn(&Stats) -> bool,
        out: &mut impl Write,
    ) -> io::Result<()> {
        let mut last = self.stats();
        loop {
            let mut stats = self.stats();
            let since = stats.elapsed - last.elapsed;
            if since >= Duration::from_secs(1) {
                stats.per_second =
                    (stats.executions - last.executions) as f64 / since.as_secs_f64();
                writeln!(out, "{stats}")?;
                last = stats.clone();
            }
            if done(&stats) {
                return Ok(());
            }
            self.step(executor)?;
        }
    }

    pub fn stats(&self) -> Stats {
        let elapsed = self.started.elapsed();
        Stats {
            elapsed,
            executions: self.executions,
            per_second: self.executions as f64 / elapsed.as_secs_f64(),
            corpus: self.corpus.entries().len(),
            edges: self.coverage.edges(),
            crashes: self.crashes.groups().len(),
            hangs: self.hangs,
        }
    }

    /// The crash groups by key.
    pub fn crashes(&self) -> &BTreeMap<String, CrashGroup> {
        self.crashes.groups()
    }

    /// Runs `self.input`. No decision here may depend on the clock: that would
    /// make two runs with the same seed differ.
    fn execute(
        &mut self,
        executor: &mut impl Executor,
        parent: Option<usize>,
        is_seed: bool,
    ) -> io::Result<()> {
        let outcome = executor.run(&self.input);
        self.executions += 1;
        match outcome.verdict {
            Verdict::Ok => {
                let new = self.coverage.merge(outcome.coverage);
                if is_seed || (self.config.feedback && new.is_some()) {
                    let parent = parent.map(|at| self.corpus.entries()[at].name.clone());
                    self.corpus.add(
                        &self.input,
                        &Origin {
                            parent: parent.as_deref(),
                            new_edges: new.unwrap_or(0),
                            execution: self.executions,
                            found: self.started.elapsed(),
                        },
                    )?;
                }
            }
            Verdict::Crash { key } => self.crashes.record(key, &self.input, self.executions)?,
            Verdict::Hang => self.hangs += 1,
            Verdict::Failed => {}
        }
        Ok(())
    }
}
