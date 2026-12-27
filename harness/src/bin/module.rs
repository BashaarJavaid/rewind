//! The harness on the Virtax host module's control device: the input's first byte picks one of two operations that
//! only read (worker/kernel/src/abi.rs), under kernel coverage. T-12 makes a target of it.

use std::fs::OpenOptions;
use std::os::fd::AsRawFd;

unsafe extern "C" {
    fn ioctl(fd: i32, request: u64, ...) -> i32;
}

const HELD: u64 = 0xc028_780c; // _IOWR('x', 12, struct Held), 5 u64
const REGIONS: u64 = 0xc028_7810; // _IOWR('x', 16, struct Regions), 5 u64

fn main() -> std::io::Result<()> {
    let control = OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/virtax-control")?;
    let kcov = harness::kcov::Kcov::start("virtax_host")?;
    harness::run(|input| {
        let operation = if input.first() == Some(&1) {
            REGIONS
        } else {
            HELD
        };
        // All zeroes asks `regions` for no entries, only their count.
        let mut argument = [0u64; 5];
        kcov.trace(|| {
            // SAFETY: both operations take a struct of 5 u64, which lives through the call.
            let answer = unsafe { ioctl(control.as_raw_fd(), operation, &raw mut argument) };
            assert_eq!(
                answer,
                0,
                "the module refused: {}",
                std::io::Error::last_os_error()
            );
        });
    })
}
