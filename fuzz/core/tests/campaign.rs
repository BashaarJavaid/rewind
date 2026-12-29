//! Whole campaigns against fake executors.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use fuzz_core::fake::{CRASH_KEY, FakeExecutor, MAGIC};
use fuzz_core::{Config, Executor, Fuzzer, Outcome, Verdict};

/// Executions allowed for finding the planted bug, for every seed below.
const BUDGET: u64 = 8_000_000;
const SEEDS: [u64; 3] = [1, 2, 3];

/// An empty directory for one test.
fn directory(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&dir);
    dir
}

fn config(seed: u64, feedback: bool) -> Config {
    Config {
        seed,
        max_len: 4096,
        feedback,
    }
}

fn fake_campaign(dir: &Path, seed: u64, feedback: bool, executions: u64) -> Fuzzer {
    let mut executor = FakeExecutor::new(256);
    let mut fuzzer = Fuzzer::new(config(seed, feedback), dir).unwrap();
    fuzzer.add_seed(&mut executor, b"").unwrap();
    fuzzer
        .run(
            &mut executor,
            |stats| stats.executions >= executions,
            &mut io::sink(),
        )
        .unwrap();
    fuzzer
}

/// Decides the verdict from the input. Its map is one edge, always hit.
struct Scripted<F>(F);

impl<F: Fn(&[u8]) -> Verdict> Executor for Scripted<F> {
    fn run(&mut self, input: &[u8]) -> Outcome<'_> {
        Outcome {
            coverage: &[1],
            verdict: (self.0)(input),
            micros: 0,
        }
    }
}

#[test]
fn feedback_finds_the_planted_bug() {
    for seed in SEEDS {
        let dir = directory(&format!("feedback-on-{seed}"));
        let fuzzer = fake_campaign(&dir, seed, true, BUDGET);
        let crash = fuzzer
            .crashes()
            .get(CRASH_KEY)
            .unwrap_or_else(|| panic!("seed {seed}: not found"));
        assert!(crash.input.starts_with(MAGIC));
    }
}

/// The negative control: the same campaign without coverage feedback.
#[test]
fn without_feedback_the_planted_bug_is_not_found() {
    for seed in SEEDS {
        let dir = directory(&format!("feedback-off-{seed}"));
        let fuzzer = fake_campaign(&dir, seed, false, BUDGET);
        assert!(fuzzer.crashes().is_empty(), "seed {seed}: found blindly");
        assert_eq!(fuzzer.stats().corpus, 1, "only the seed input is kept");
    }
}

/// The corpus in the order it was found, without the time column.
fn listing(dir: &Path) -> Vec<String> {
    let index = fs::read_to_string(dir.join("corpus/index.tsv")).unwrap();
    index
        .lines()
        .map(|line| line.rsplit_once('\t').unwrap().0.to_owned())
        .collect()
}

#[test]
fn the_same_seed_gives_the_same_corpus_in_the_same_order() {
    let run = |name, seed| {
        let dir = directory(name);
        fake_campaign(&dir, seed, true, 200_000);
        // Each input has a line in the index, and the index its own file.
        let files = fs::read_dir(dir.join("corpus")).unwrap().count();
        let listing = listing(&dir);
        assert_eq!(files, listing.len() + 1);
        listing
    };
    let first = run("same-seed-a", 7);
    assert!(first.len() > 20, "too small to show an order");
    assert_eq!(first, run("same-seed-b", 7));
    assert_ne!(first, run("other-seed", 8));
}

#[test]
fn crashes_with_one_key_are_stored_once_with_the_smallest_input() {
    let dir = directory("triage");
    let mut executor = Scripted(|input: &[u8]| Verdict::Crash {
        key: format!("bug {}", input[0] as char),
    });
    let mut fuzzer = Fuzzer::new(config(0, true), &dir).unwrap();
    for input in [&b"a22"[..], b"a1", b"a333", b"b4444", b"a0"] {
        fuzzer.add_seed(&mut executor, input).unwrap();
    }

    let crashes: Vec<_> = fuzzer
        .crashes()
        .iter()
        .map(|(key, crash)| (key.as_str(), &crash.input[..], crash.first_execution))
        .collect();
    assert_eq!(
        crashes,
        [("bug a", &b"a1"[..], 1), ("bug b", &b"b4444"[..], 4)]
    );

    let mut stored = Vec::new();
    for file in fs::read_dir(dir.join("crashes")).unwrap() {
        let path = file.unwrap().path();
        if path.extension().unwrap() == "key" {
            let key = fs::read_to_string(&path).unwrap();
            stored.push((key, fs::read(path.with_extension("input")).unwrap()));
        }
    }
    stored.sort();
    assert_eq!(
        stored,
        [
            ("bug a".to_owned(), b"a1".to_vec()),
            ("bug b".to_owned(), b"b4444".to_vec())
        ]
    );
    assert_eq!(fs::read_dir(dir.join("crashes")).unwrap().count(), 4);
}

#[test]
fn a_campaign_goes_on_after_hangs_and_does_not_keep_them() {
    let dir = directory("hangs");
    let mut executor = Scripted(|input: &[u8]| {
        if input.len() % 2 == 1 {
            Verdict::Hang
        } else {
            Verdict::Ok
        }
    });
    let mut fuzzer = Fuzzer::new(config(0, true), &dir).unwrap();
    fuzzer.add_seed(&mut executor, b"hangs").unwrap();
    fuzzer
        .run(
            &mut executor,
            |stats| stats.executions >= 1000,
            &mut io::sink(),
        )
        .unwrap();
    let stats = fuzzer.stats();
    assert!(stats.hangs > 100 && stats.hangs < 900, "{stats}");
    assert_eq!((stats.corpus, stats.crashes), (1, 0), "{stats}");
}

#[test]
fn a_failure_of_the_executor_is_neither_a_hang_nor_kept() {
    let dir = directory("failed");
    let mut executor = Scripted(|_: &[u8]| Verdict::Failed);
    let mut fuzzer = Fuzzer::new(config(0, true), &dir).unwrap();
    fuzzer.add_seed(&mut executor, b"seed").unwrap();
    let stats = fuzzer.stats();
    assert_eq!((stats.executions, stats.hangs), (1, 0), "{stats}");
    assert_eq!((stats.corpus, stats.crashes), (0, 0), "{stats}");
}

#[test]
fn bad_starts_are_refused() {
    let dir = directory("refused");
    let mut fuzzer = Fuzzer::new(config(0, true), &dir).unwrap();
    let mut executor = FakeExecutor::new(256);
    let error = fuzzer.add_seed(&mut executor, &[0; 4097]).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);

    let error = Fuzzer::new(config(0, true), &dir).err().unwrap();
    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
}
