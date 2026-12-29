//! What runs the fuzzer's inputs on machines: [`Rewinder`], on one machine that is put back to its mark after each
//! input, and [`Stock`], the baseline, on a new machine from a point for each input, through the public API alone.
//! [`Worker`] is between them: one machine that is put back after each input, through the public API alone.

mod guest;
mod phases;
mod rewinder;
// The machine that Rewind's host tool runs, as it is.
#[allow(dead_code)]
#[path = "../../../rewind/src/standalone.rs"]
mod standalone;
mod stock;
mod worker;

pub use phases::Phases;
pub use rewinder::Rewinder;
pub use standalone::Files;
pub use stock::Stock;
pub use worker::Worker;

/// The longest input. The seeds have up to 258 bytes; the harness takes 64 KiB, which would only make inputs slow.
pub const LONGEST: usize = 512;

/// The sizes of the harness's coverage map and its crash report (harness/src/lib.rs).
const MAP: usize = 64 << 10;
const REPORT: usize = 4 << 10;

/// The crash of a report: its first line is the key.
fn crash(report: &[u8]) -> fuzz_core::Verdict {
    let report = report.split(|byte| *byte == 0).next().unwrap_or_default();
    let key = report
        .split(|byte| *byte == b'\n')
        .next()
        .unwrap_or_default();
    fuzz_core::Verdict::Crash {
        key: String::from_utf8_lossy(key).into_owned(),
    }
}
