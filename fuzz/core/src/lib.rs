//! The host-side half of the fuzzer: mutation, coverage accounting, the
//! corpus, crash triage and statistics. It runs no target itself. Everything
//! about the machine is behind [`Executor`].

mod corpus;
mod coverage;
pub mod fake;
mod fuzzer;
mod mutate;
mod rng;
mod triage;

pub use fuzzer::{Config, Fuzzer, Stats};
pub use triage::CrashGroup;

/// How one input ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Ok,
    /// `key` must be equal for two crashes with the same cause, on every run:
    /// no addresses, process numbers or times in it.
    Crash {
        key: String,
    },
    Hang,
    /// The executor failed, which says nothing about the input. It is not counted as a hang.
    Failed,
}

/// What one input did. `coverage` holds one hit counter per edge.
pub struct Outcome<'a> {
    pub coverage: &'a [u8],
    pub verdict: Verdict,
    pub micros: u64,
}

pub trait Executor {
    /// Run one input from the marked state and leave the machine back at the mark.
    fn run(&mut self, input: &[u8]) -> Outcome<'_>;
}
