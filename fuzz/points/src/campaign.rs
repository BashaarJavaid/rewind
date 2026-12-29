//! One campaign on several machines from one point. Each machine has its own fuzzer and its own random numbers; what one
//! finds the others take over with its map, as an input does the same on each, and a directory keeps all of it. A crash
//! and a state worth starting from are saved as points beside
//! it, each taken of one more machine from the same point: a point ends the mark of the machine it is taken of.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, Mutex, mpsc};
use std::time::{Duration, Instant};

use fuzz_core::{Config, Executor, Fuzzer, Outcome, Verdict};
use virtax::PointId;

use crate::cluster::{Cluster, TARGET, block};
use crate::pointed::{Pointed, once};

/// The longest input, as in ../exec.
const LONGEST: usize = 512;
/// Where the guest's tracer finds a crash's input and key.
const SAVED: &str = "/tmp/crash";

#[derive(clap::Args)]
pub struct Words {
    /// The point every machine starts from.
    #[arg(long)]
    point: String,
    #[arg(long, default_value_t = 1)]
    machines: usize,
    /// Where the corpus, the crashes and what was saved go. A new directory each time.
    #[arg(long)]
    dir: PathBuf,
    /// Directories of seeds: a target's, or the `shared` of a campaign before.
    #[arg(long, required = true)]
    seeds: Vec<PathBuf>,
    /// The first machine's random numbers; the next machine's are of the next number.
    #[arg(long, default_value_t = 1)]
    seed: u64,
    #[arg(long)]
    seconds: u64,
    /// Milliseconds of the host's time without an answer after which an input hangs.
    #[arg(long, default_value_t = 5000)]
    budget_ms: u64,
    /// Check one rewind in so many with the oracle, and stop at one that is not exact; 0 for none.
    #[arg(long, default_value_t = 500)]
    check: u64,
    /// Save the state after an input that opened so many edges no machine had seen.
    #[arg(long, default_value_t = 50)]
    state_edges: usize,
    /// So many seconds from the start on: before, nearly every input opens many, and leads nowhere far.
    #[arg(long, default_value_t = 30)]
    state_after: u64,
    /// How many states to save at most.
    #[arg(long, default_value_t = 0)]
    states: usize,
}

/// What is to become a point.
enum Save {
    Crash { key: String, input: Vec<u8> },
    State { why: String, input: Vec<u8> },
}

/// An input that opened an edge on machine `by`, and its map.
struct Find {
    by: usize,
    input: Vec<u8>,
    map: Vec<u8>,
}

struct Shared {
    directory: PathBuf,
    finds: Mutex<Vec<Arc<Find>>>,
    /// Which edges any machine's input took, those that crashed or hung left out, as the core does.
    seen: Mutex<Vec<bool>>,
    keys: Mutex<BTreeSet<String>>,
    states: AtomicUsize,
    executions: AtomicU64,
    hangs: AtomicU64,
    exact: AtomicU64,
    looked: AtomicU64,
    failed: AtomicBool,
}

impl Shared {
    /// How many edges of `map` no machine had seen, which are seen now.
    fn opened(&self, map: &[u8]) -> usize {
        let mut seen = self.seen.lock().expect("no panic while it is held");
        seen.resize(map.len(), false);
        let mut new = 0;
        for (hits, seen) in map.iter().zip(seen.iter_mut()) {
            if *hits != 0 && !*seen {
                *seen = true;
                new += 1;
            }
        }
        new
    }

    fn edges(&self) -> usize {
        let seen = self.seen.lock().expect("no panic while it is held");
        seen.iter().filter(|seen| **seen).count()
    }
}

/// The machine, and what its last input was and did, which the core does not tell.
struct Watched<'a> {
    machine: Pointed,
    shared: &'a Shared,
    input: Vec<u8>,
    verdict: Verdict,
    /// Edges that are new to all machines.
    opened: usize,
}

impl Executor for Watched<'_> {
    fn run(&mut self, input: &[u8]) -> Outcome<'_> {
        self.input.clear();
        self.input.extend_from_slice(input);
        let Outcome {
            verdict, micros, ..
        } = self.machine.run(input);
        self.opened = match verdict {
            Verdict::Ok => self.shared.opened(&self.machine.coverage),
            _ => 0,
        };
        self.verdict = verdict.clone();
        self.shared.executions.fetch_add(1, Ordering::Relaxed);
        Outcome {
            coverage: &self.machine.coverage,
            verdict,
            micros,
        }
    }
}

/// What an input did, told to the core without running it once more.
struct Again<'a>(&'a [u8]);

impl Executor for Again<'_> {
    fn run(&mut self, _: &[u8]) -> Outcome<'_> {
        Outcome {
            coverage: self.0,
            verdict: Verdict::Ok,
            micros: 0,
        }
    }
}

/// Every file of the seeds' directories but a corpus's index.
fn seeds(from: &[PathBuf]) -> std::io::Result<Vec<Vec<u8>>> {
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

struct One<'a> {
    words: &'a Words,
    number: usize,
    shared: &'a Shared,
    saves: mpsc::Sender<Save>,
    /// Edges that this machine's core has, to tell which of the others' finds are new to it.
    own: Vec<bool>,
    /// How many of the shared finds were looked at.
    taken: usize,
    began: Instant,
}

impl One<'_> {
    fn error(why: impl ToString) -> String {
        why.to_string()
    }

    /// After each input: what the core does not do with it.
    fn after(&mut self, last: &Watched, seeding: bool) -> Result<(), String> {
        let shared = self.shared;
        match &last.verdict {
            Verdict::Ok => {
                let mut new = false;
                self.own.resize(last.machine.coverage.len(), false);
                for (hits, own) in last.machine.coverage.iter().zip(&mut self.own) {
                    new |= *hits != 0 && !*own;
                    *own |= *hits != 0;
                }
                if !seeding && new {
                    let name = format!("{}-{:06}", self.number, last.machine.ran);
                    std::fs::write(shared.directory.join(name), &last.input)
                        .map_err(Self::error)?;
                    let find = Find {
                        by: self.number,
                        input: last.input.clone(),
                        map: last.machine.coverage.clone(),
                    };
                    let mut finds = shared.finds.lock().expect("no panic while it is held");
                    finds.push(Arc::new(find));
                }
                let late = self.began.elapsed().as_secs() >= self.words.state_after;
                if !seeding && late && last.opened >= self.words.state_edges {
                    let number = shared.states.fetch_add(1, Ordering::Relaxed);
                    if number < self.words.states {
                        let why = format!("{} new edges", last.opened);
                        let input = last.input.clone();
                        let _ = self.saves.send(Save::State { why, input });
                    }
                }
            }
            Verdict::Crash { key } => {
                let mut keys = shared.keys.lock().expect("no panic while it is held");
                if keys.insert(key.clone()) {
                    let (key, input) = (key.clone(), last.input.clone());
                    let _ = self.saves.send(Save::Crash { key, input });
                }
            }
            Verdict::Hang => {
                shared.hangs.fetch_add(1, Ordering::Relaxed);
                last.machine.keep(&self.words.dir, "hang", &last.input);
            }
            Verdict::Failed => {}
        }
        Ok(())
    }

    /// Takes over what the others found since it was last asked and is new here, without running it once more.
    fn others(&mut self, fuzzer: &mut Fuzzer) -> Result<(), String> {
        let found = {
            let finds = self.shared.finds.lock().expect("no panic while it is held");
            finds[self.taken..].to_vec()
        };
        self.taken += found.len();
        for find in found.iter().filter(|find| find.by != self.number) {
            let mut edges = find.map.iter().zip(&self.own);
            if edges.any(|(hits, own)| *hits != 0 && !*own) {
                fuzzer
                    .add_seed(&mut Again(&find.map), &find.input)
                    .map_err(Self::error)?;
                for (hits, own) in find.map.iter().zip(&mut self.own) {
                    *own |= *hits != 0;
                }
            }
        }
        Ok(())
    }

    fn fuzz(mut self, machine: Pointed, seeds: &[Vec<u8>], begin: &Barrier) -> Result<(), String> {
        let config = Config {
            seed: self.words.seed + self.number as u64,
            max_len: LONGEST,
            feedback: true,
        };
        let directory = self.words.dir.join(self.number.to_string());
        let mut machine = Watched {
            machine,
            shared: self.shared,
            input: Vec::new(),
            verdict: Verdict::Ok,
            opened: 0,
        };
        begin.wait();
        let end = Instant::now() + Duration::from_secs(self.words.seconds);
        let mut fuzzer = Fuzzer::new(config, &directory).map_err(Self::error)?;
        for seed in seeds {
            if machine.machine.stopped.is_none() && Instant::now() < end {
                fuzzer.add_seed(&mut machine, seed).map_err(Self::error)?;
                self.after(&machine, true)?;
            }
        }
        while machine.machine.stopped.is_none() && Instant::now() < end {
            fuzzer.step(&mut machine).map_err(Self::error)?;
            self.after(&machine, false)?;
            self.others(&mut fuzzer)?;
        }
        let machine = machine.machine;
        self.shared
            .exact
            .fetch_add(machine.exact, Ordering::Relaxed);
        self.shared
            .looked
            .fetch_add(machine.looked(), Ordering::Relaxed);
        match &machine.stopped {
            Some(why) => Err(format!("STOPPED {} at {why}", machine.id())),
            None => Ok(()),
        }
    }
}

/// Takes a point of one more machine from `from`: for a crash, just before the input, which the point has with it;
/// for a state, after it.
fn save(
    cluster: &Cluster,
    from: &PointId,
    at: u64,
    what: &Save,
    budget: Duration,
) -> Result<PointId, String> {
    match what {
        Save::Crash { key, input } => {
            let machine = cluster.start(from, "fuzz: saves a crash")?;
            machine.put(&format!("{SAVED}/input"), input)?;
            machine.put(&format!("{SAVED}/key"), key.as_bytes())?;
            machine.capture("crash", &format!("crash: {key}"), at)
        }
        Save::State { why, input } => {
            let machine = cluster.start(from, "fuzz: saves a state")?;
            once(&machine, at, input, budget)?;
            // What the map has at a mark is taken for every input's own.
            machine.run(&format!("{TARGET}/tracer clear"))?;
            machine.capture("state", &format!("state: {why}"), at)
        }
    }
}

/// Saves the state after an input that somebody chose, and not a campaign.
pub fn state(cluster: &Cluster, from: &str, input: &Path) -> Result<PointId, String> {
    let from = PointId::from(from);
    let at = block(&cluster.point(&from)?)?;
    let what = Save::State {
        why: input
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        input: std::fs::read(input).map_err(|error| error.to_string())?,
    };
    save(cluster, &from, at, &what, Duration::from_secs(5))
}

fn line(shared: &Shared, words: &Words, time: f64, executions: u64, rate: f64) -> String {
    format!(
        "time={time:.1}s machines={} execs={executions} execs/s={rate:.1} shared={} edges={} crashes={} hangs={}",
        words.machines,
        std::fs::read_dir(&shared.directory).map_or(0, Iterator::count),
        shared.edges(),
        shared.keys.lock().expect("no panic while it is held").len(),
        shared.hangs.load(Ordering::Relaxed),
    )
}

pub fn run(cluster: &Cluster, words: &Words) -> Result<bool, String> {
    let text = |error: std::io::Error| error.to_string();
    let budget = Duration::from_millis(words.budget_ms);
    let point = PointId::from(words.point.as_str());
    let at = block(&cluster.point(&point)?)?;
    std::fs::create_dir(&words.dir).map_err(|error| format!("{:?}: {error}", words.dir))?;
    let shared = Shared {
        directory: words.dir.join("shared"),
        finds: Mutex::default(),
        seen: Mutex::default(),
        keys: Mutex::default(),
        states: AtomicUsize::new(0),
        executions: AtomicU64::new(0),
        hangs: AtomicU64::new(0),
        exact: AtomicU64::new(0),
        looked: AtomicU64::new(0),
        failed: AtomicBool::new(false),
    };
    std::fs::create_dir(&shared.directory).map_err(text)?;
    let seeds = seeds(&words.seeds).map_err(text)?;
    let machines: Vec<_> = std::thread::scope(|scope| {
        let start = || {
            let machine = cluster.start(&point, "fuzz: rewinds")?;
            Pointed::new(machine, at, budget, words.check)
        };
        let starts: Vec<_> = (0..words.machines).map(|_| scope.spawn(start)).collect();
        let ready = starts
            .into_iter()
            .map(|start| start.join().expect("no panic"));
        ready.collect::<Result<_, String>>()
    })?;
    let began = Instant::now();
    let begin = Barrier::new(words.machines);
    let (saves, to_save) = mpsc::channel();
    std::thread::scope(|scope| {
        let mut running = Vec::new();
        for (number, machine) in machines.into_iter().enumerate() {
            let one = One {
                words,
                number,
                shared: &shared,
                saves: saves.clone(),
                own: Vec::new(),
                taken: 0,
                began,
            };
            // Each begins with other seeds: the core gives every one of them 128 turns before it goes on.
            let mut seeds = seeds.clone();
            let from = number * seeds.len() / words.machines;
            seeds.rotate_left(from);
            let (begin, shared) = (&begin, &shared);
            running.push(scope.spawn(move || {
                if let Err(why) = one.fuzz(machine, &seeds, begin) {
                    eprintln!("machine {number}: {why}");
                    shared.failed.store(true, Ordering::Relaxed);
                }
            }));
        }
        drop(saves);
        let saver = scope.spawn(|| saver(cluster, words, &shared, &point, at, to_save, began));
        let mut before = (0, Instant::now());
        while running.iter().any(|machine| !machine.is_finished()) {
            std::thread::sleep(Duration::from_millis(100));
            let since = before.1.elapsed().as_secs_f64();
            if since < 1.0 {
                continue;
            }
            let executions = shared.executions.load(Ordering::Relaxed);
            let rate = (executions - before.0) as f64 / since;
            let time = began.elapsed().as_secs_f64();
            println!("{}", line(&shared, words, time, executions, rate));
            before = (executions, Instant::now());
        }
        drop(saver);
    });
    // The clock of the rate is the campaign's own: machines that are being removed, and points, come after it.
    let executions = shared.executions.load(Ordering::Relaxed);
    let time = words.seconds as f64;
    println!(
        "sum: {} exact={}/{}",
        line(&shared, words, time, executions, executions as f64 / time),
        shared.exact.load(Ordering::Relaxed),
        shared.looked.load(Ordering::Relaxed)
    );
    let seen = shared.seen.lock().expect("no panic while it is held");
    let seen: Vec<u8> = seen.iter().map(|seen| u8::from(*seen)).collect();
    std::fs::write(words.dir.join("edges"), seen).map_err(text)?;
    Ok(!shared.failed.load(Ordering::Relaxed))
}

/// Saves one after the other, beside the campaign, and says which points came of it. `points` lists them.
fn saver(
    cluster: &Cluster,
    words: &Words,
    shared: &Shared,
    from: &PointId,
    at: u64,
    saves: mpsc::Receiver<Save>,
    began: Instant,
) {
    let mut number = 0;
    for what in saves {
        let (time, since) = (began.elapsed().as_secs_f64(), Instant::now());
        let (kind, text, input) = match &what {
            Save::Crash { key, input } => ("crash", key.clone(), input),
            Save::State { why, input } => ("state", why.clone(), input),
        };
        number += 1;
        let kept = words.dir.join(format!("{kind}-{number}"));
        let saved = save(
            cluster,
            from,
            at,
            &what,
            Duration::from_millis(words.budget_ms),
        )
        .and_then(|point| {
            std::fs::write(&kept, format!("{point}\n{text}\n"))
                .and_then(|()| std::fs::write(kept.with_extension("input"), input))
                .map_err(|error| error.to_string())?;
            Ok(point)
        });
        match saved {
            Ok(point) => println!(
                "{kind} saved: {} is point {point}, found at {time:.1} s, saved in {:.1} s: {text}",
                kept.display(),
                since.elapsed().as_secs_f64()
            ),
            Err(why) => {
                eprintln!("{kind} NOT saved: {why}: {text}");
                shared.failed.store(true, Ordering::Relaxed);
            }
        }
    }
}

/// How many edges the campaign that left `one` reached and none of the others did.
pub fn only(one: &Path, others: &[PathBuf]) -> Result<usize, String> {
    let read = |dir: &Path| std::fs::read(dir.join("edges")).map_err(|error| error.to_string());
    let mut left = read(one)?;
    for other in others {
        for (left, other) in left.iter_mut().zip(read(other)?) {
            *left &= !other;
        }
    }
    Ok(left.iter().filter(|left| **left == 1).count())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_edge_is_only_one_campaigns_when_no_other_has_it() {
        let work = std::env::temp_dir().join(format!("fuzz-points-{}", std::process::id()));
        let campaign = |name: &str, edges: [u8; 4]| {
            let dir = work.join(name);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("edges"), edges).unwrap();
            dir
        };
        let one = campaign("one", [1, 1, 1, 0]);
        let others = [
            campaign("two", [1, 0, 0, 1]),
            campaign("three", [0, 1, 0, 0]),
        ];
        assert_eq!(only(&one, &others[..1]), Ok(2));
        assert_eq!(only(&one, &others), Ok(1));
        std::fs::remove_dir_all(work).unwrap();
    }
}
