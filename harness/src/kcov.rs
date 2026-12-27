//! Kernel coverage of this thread's own system calls (docs.kernel.org/dev-tools/kcov.html), of the code built with
//! KCOV_INSTRUMENT=y. Needs debugfs mounted at /sys/kernel/debug.

use std::fs::{File, OpenOptions};
use std::io::{self, Error};
use std::os::fd::AsRawFd;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::c;

const INIT_TRACE: u64 = 0x8008_6301; // _IOR('c', 1, unsigned long)
const ENABLE: u64 = 0x6364; // _IO('c', 100)
const TRACE_PC: u64 = 0;
/// Program counters one input may leave; the kernel drops what is past them.
const MOST: usize = 64 << 10;

pub struct Kcov {
    _file: File,
    /// How many program counters there are, then each.
    trace: &'static [AtomicU64],
    text: u64,
}

impl Kcov {
    /// Traces this thread from now on; edges are told by their place in the text of `module`, the same at every boot.
    pub fn start(module: &str) -> io::Result<Self> {
        let text = std::fs::read_to_string(format!("/sys/module/{module}/sections/.text"))?;
        let text =
            u64::from_str_radix(text.trim().trim_start_matches("0x"), 16).map_err(Error::other)?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open("/sys/kernel/debug/kcov")?;
        let fd = file.as_raw_fd();
        // SAFETY: takes a number.
        if unsafe { c::ioctl(fd, INIT_TRACE, MOST) } != 0 {
            return Err(Error::last_os_error());
        }
        // SAFETY: a new mapping of the size kcov was set up with, placed by the kernel.
        let at = unsafe {
            c::mmap(
                std::ptr::null_mut(),
                MOST * 8,
                c::PROT_READ_WRITE,
                c::MAP_SHARED,
                fd,
                0,
            )
        };
        // SAFETY: takes a number.
        if at.addr() == usize::MAX || unsafe { c::ioctl(fd, ENABLE, TRACE_PC) } != 0 {
            return Err(Error::last_os_error());
        }
        // SAFETY: the mapping is MOST words, aligned, and never unmapped.
        let trace = unsafe { std::slice::from_raw_parts(at.cast(), MOST) };
        Ok(Self {
            _file: file,
            trace,
            text,
        })
    }

    /// Runs `call`, marks the edges it took in the coverage map, and answers how many blocks it went through.
    pub fn trace(&self, call: impl FnOnce()) -> usize {
        self.trace[0].store(0, Ordering::Relaxed);
        call();
        let count = (self.trace[0].load(Ordering::Relaxed) as usize).min(MOST - 1);
        let mut before = 0;
        for pc in &self.trace[1..=count] {
            // The top 16 bits of a Fibonacci hash spread the blocks over the map; an edge is two of them (AFL's way).
            let block = pc
                .load(Ordering::Relaxed)
                .wrapping_sub(self.text)
                .wrapping_mul(0x9e37_79b9_7f4a_7c15)
                >> 48;
            crate::cover((block ^ before) as usize);
            before = block >> 1;
        }
        count
    }
}
