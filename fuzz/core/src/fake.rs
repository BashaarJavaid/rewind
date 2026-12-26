//! An in-process stand-in for a machine, for tests: a small function with
//! simulated edges. Its bug is a returned verdict, nothing really crashes.

use std::time::Instant;

use crate::{Executor, Outcome, Verdict};

/// The planted bug is behind this value, compared byte by byte as `memcmp`
/// does, so each right byte is one more edge. A blind guess has one chance in
/// 2^48; coverage finds the bytes one at a time.
pub const MAGIC: &[u8] = b"REWIND";

pub const CRASH_KEY: &str = "fake: magic value accepted";

pub struct FakeExecutor {
    coverage: Vec<u8>,
}

impl FakeExecutor {
    /// The map size only sets how much work a map is to clear and to scan.
    pub fn new(map_size: usize) -> Self {
        assert!(map_size >= 256, "the fake target has edges up to 255");
        Self {
            coverage: vec![0; map_size],
        }
    }

    fn hit(&mut self, edge: usize) {
        self.coverage[edge] = self.coverage[edge].saturating_add(1);
    }
}

impl Executor for FakeExecutor {
    fn run(&mut self, input: &[u8]) -> Outcome<'_> {
        let started = Instant::now();
        self.coverage.fill(0);

        // Edges that lead nowhere: a loop with a branch on every byte.
        for byte in input {
            self.hit(usize::from(byte >> 4));
        }

        let mut verdict = Verdict::Crash {
            key: CRASH_KEY.to_owned(),
        };
        for (at, wanted) in MAGIC.iter().enumerate() {
            if input.get(at) != Some(wanted) {
                verdict = Verdict::Ok;
                break;
            }
            self.hit(128 + at);
        }

        Outcome {
            coverage: &self.coverage,
            verdict,
            micros: started.elapsed().as_micros() as u64,
        }
    }
}
