//! The in-guest half of the fuzzer (DESIGN.md §9): hands a target the inputs
//! the host writes into guest memory, and tells the host what became of each
//! by one byte written to an I/O port. Needs root, and no device of any kind.
//!
//! Everything shared with the host lies in one 2 MiB huge page, so that each
//! part is one unbroken guest-physical range that stays where it is: the
//! kernel neither swaps a hugetlb page nor compacts it (mm/compaction.c,
//! isolate_migratepages_block, skips one). Where it is comes from
//! /proc/self/pagemap, which shows frame numbers to CAP_SYS_ADMIN.
//!
//! To the port: the block's guest-physical address as 8 bytes, the lowest
//! first, then READY, then one DONE or CRASH for each input.

pub mod kcov;

use std::fs::File;
use std::io::{self, Error, Write};
use std::os::unix::fs::FileExt;
use std::sync::atomic::{AtomicPtr, AtomicU8, AtomicU32, Ordering};

/// The VMM's harness port (worker/vmm/src/vm/harness.rs).
const PORT: u16 = 0x700;
const READY: u8 = 0x01;
const DONE: u8 = 0x02;
const CRASH: u8 = 0x03;

pub const INPUT: usize = 64 << 10;
pub const MAP: usize = 64 << 10;
pub const REPORT: usize = 4 << 10;

const MAGIC: [u8; 8] = *b"rewind01";
const HUGE: usize = 2 << 20;

/// A guest-physical range.
#[repr(C)]
struct Range {
    at: u64,
    size: u64,
}

#[repr(C)]
struct Block {
    magic: [u8; 8],
    input: Range,
    coverage: Range,
    report: Range,
    /// How many bytes of the input the host wrote, set before `turn`.
    length: AtomicU32,
    /// Made one more by the host once an input is there.
    turn: AtomicU32,
}

/// The huge page: the block's own page, then what it names.
#[repr(C)]
struct Shared {
    block: Block,
    _rest: [u8; 4096 - size_of::<Block>()],
    report: [u8; REPORT],
    input: [u8; INPUT],
    coverage: [AtomicU8; MAP],
}

static SHARED: AtomicPtr<Shared> = AtomicPtr::new(std::ptr::null_mut());

mod c {
    use std::ffi::{c_int, c_long, c_ulong, c_void};
    pub const PROT_READ_WRITE: c_int = 3;
    pub const MAP_SHARED: c_int = 0x01;
    pub const MAP_ANONYMOUS: c_int = 0x20;
    pub const MAP_HUGETLB: c_int = 0x40000;
    unsafe extern "C" {
        pub fn mmap(
            at: *mut c_void,
            size: usize,
            prot: c_int,
            flags: c_int,
            fd: c_int,
            offset: c_long,
        ) -> *mut c_void;
        pub fn ioperm(from: c_ulong, count: c_ulong, on: c_int) -> c_int;
        pub fn signal(signal: c_int, handler: extern "C" fn(c_int)) -> usize;
        pub fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
    }
}

fn say(byte: u8) {
    // SAFETY: `run` got the port from ioperm before anything speaks; an I/O write touches no memory.
    unsafe {
        std::arch::asm!("out dx, al", in("dx") PORT, in("al") byte, options(nomem, nostack, preserves_flags))
    };
}

fn answered() -> bool {
    let answer: u8;
    // SAFETY: as in `say`.
    unsafe {
        std::arch::asm!("in al, dx", in("dx") PORT, out("al") answer, options(nomem, nostack, preserves_flags))
    };
    answer != 0xff
}

/// Counts one more pass over an edge of the target. Does nothing before `run`.
pub fn cover(edge: usize) {
    // SAFETY: the pointer is null or the huge page, which is never unmapped.
    if let Some(shared) = unsafe { SHARED.load(Ordering::Relaxed).as_ref() } {
        let count = &shared.coverage[edge % MAP];
        count.store(
            count.load(Ordering::Relaxed).saturating_add(1),
            Ordering::Relaxed,
        );
    }
}

/// Tells the host that the target crashed, and why; does not return.
pub fn crash(why: &str) -> ! {
    // SAFETY: `run` set the pointer to the huge page; the host reads the report only after CRASH, and one thread writes it.
    let report = unsafe { &mut (*SHARED.load(Ordering::Relaxed)).report };
    let length = why.len().min(REPORT - 1);
    report[..length].copy_from_slice(&why.as_bytes()[..length]);
    report[length] = 0;
    say(CRASH);
    loop {
        std::hint::spin_loop();
    }
}

extern "C" fn fatal(signal: i32) {
    crash(match signal {
        4 => "SIGILL",
        6 => "SIGABRT",
        7 => "SIGBUS",
        8 => "SIGFPE",
        11 => "SIGSEGV",
        _ => "a signal",
    });
}

fn huge_page() -> io::Result<*mut Shared> {
    const POOL: &str = "/proc/sys/vm/nr_hugepages";
    if std::fs::read_to_string(POOL)?.trim() == "0" {
        std::fs::write(POOL, "1")?;
    }
    let flags = c::MAP_SHARED | c::MAP_ANONYMOUS | c::MAP_HUGETLB;
    // SAFETY: a new anonymous mapping, placed by the kernel.
    let at = unsafe { c::mmap(std::ptr::null_mut(), HUGE, c::PROT_READ_WRITE, flags, -1, 0) };
    if at.addr() == usize::MAX {
        return Err(Error::other(format!(
            "no 2 MiB huge page: {}",
            Error::last_os_error()
        )));
    }
    // SAFETY: the mapping is HUGE bytes and writable; this makes its page present.
    unsafe { at.cast::<u8>().write_volatile(0) };
    Ok(at.cast())
}

/// The guest-physical address behind `at` (docs.kernel.org/admin-guide/mm/pagemap.html).
fn physical(at: usize) -> io::Result<u64> {
    let mut entry = [0; 8];
    File::open("/proc/self/pagemap")?.read_exact_at(&mut entry, (at / 4096 * 8) as u64)?;
    let entry = u64::from_le_bytes(entry);
    let frame = entry & ((1 << 55) - 1);
    if entry >> 63 == 0 || frame == 0 {
        return Err(Error::other(
            "pagemap shows no frame: CAP_SYS_ADMIN is needed",
        ));
    }
    Ok(frame * 4096 + (at % 4096) as u64)
}

/// Runs `target` on every input the host writes, for ever.
pub fn run(mut target: impl FnMut(&[u8])) -> io::Result<()> {
    const { assert!(size_of::<Shared>() <= HUGE && size_of::<Block>() <= 4096) };
    // SAFETY: takes no pointer.
    if unsafe { c::ioperm(PORT.into(), 1, 1) } != 0 {
        return Err(Error::last_os_error());
    }
    if !answered() {
        return Err(Error::other("this machine's VMM has no harness port"));
    }
    let shared = huge_page()?;
    let base = physical(shared.addr())?;
    let range = |offset: usize, size: usize| Range {
        at: base + offset as u64,
        size: size as u64,
    };
    // SAFETY: the page is Shared, zeroed by the kernel, and nothing else has it yet.
    unsafe {
        (&raw mut (*shared).block).write(Block {
            magic: MAGIC,
            input: range(std::mem::offset_of!(Shared, input), INPUT),
            coverage: range(std::mem::offset_of!(Shared, coverage), MAP),
            report: range(std::mem::offset_of!(Shared, report), REPORT),
            length: AtomicU32::new(0),
            turn: AtomicU32::new(0),
        });
    }
    SHARED.store(shared, Ordering::Relaxed);
    for signal in [4, 6, 7, 8, 11] {
        // SAFETY: the handler only writes the shared page and the port, and does not return.
        unsafe { c::signal(signal, fatal) };
    }
    println!("harness: the block is at guest-physical {base:#x}");
    io::stdout().flush()?;

    base.to_le_bytes().into_iter().for_each(say);
    say(READY);
    // SAFETY: the page is mapped for as long as the program runs, and these two are atomics.
    let (length, turn) = unsafe { (&(*shared).block.length, &(*shared).block.turn) };
    let mut taken = 0;
    loop {
        // Without the pause instruction, on which a nested host may leave the guest each time.
        while turn.load(Ordering::Acquire) == taken {}
        taken = turn.load(Ordering::Relaxed);
        let length = (length.load(Ordering::Relaxed) as usize).min(INPUT);
        // SAFETY: the host writes the input only before it makes `turn` one more, and not again until DONE.
        target(unsafe { std::slice::from_raw_parts((&raw const (*shared).input).cast(), length) });
        std::sync::atomic::fence(Ordering::Release);
        say(DONE);
    }
}
