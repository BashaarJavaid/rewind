//! The in-guest half of the fuzzer (DESIGN.md §9): hands a target the inputs
//! the host writes into guest memory, and tells the host what became of each
//! by one byte written to an I/O port. Needs root, and no device of any kind.
//!
//! Everything shared with the host lies in one 2 MiB huge page, so that each
//! part is one unbroken guest-physical range that stays where it is: the
//! kernel neither swaps a hugetlb page nor compacts it (mm/compaction.c,
//! isolate_migratepages_block, skips one). It is not mlocked. Where it is comes from
//! /proc/self/pagemap, which shows frame numbers to CAP_SYS_ADMIN.
//!
//! The address holds for a machine whose size is fixed: memory taken out of a
//! running machine (virtio-mem) could move or lose the page.
//!
//! To the port: the block's guest-physical address as 8 bytes, the lowest
//! first, then READY, then one DONE or CRASH for each input.
//!
//! The target runs in a child of the harness, and the parent tells the host
//! how the child ended, so that every end is a CRASH: a signal, on whatever
//! stack, and also a plain exit. The report's first line is the crash's key,
//! the same for the same crash at every boot; the lines after it are detail.

pub mod kcov;
pub mod kernel;
mod pages;
mod stack;

use std::fs::File;
use std::io::{self, Error, Write};
use std::os::unix::fs::FileExt;
use std::sync::atomic::{AtomicPtr, AtomicU8, AtomicU32, Ordering};
use std::time::Duration;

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
    /// Of the inputs since READY, for a target whose inputs are calls: how
    /// many calls were made, and how many the target took.
    calls: AtomicU32,
    accepted: AtomicU32,
    /// Whose each page of memory is, for the view (`pages`); no size without it.
    pages: Range,
}

/// The huge page: the block's own page, then what it names.
#[repr(C)]
struct Shared {
    block: Block,
    _rest: [u8; 4096 - size_of::<Block>()],
    report: [u8; REPORT],
    input: [u8; INPUT],
    coverage: [AtomicU8; MAP],
    /// The harness's own from here on: whether READY was said, whether CRASH
    /// was, and where the target was when it ended.
    ready: AtomicU8,
    crashed: AtomicU8,
    ended: stack::Ended,
    pages: [u8; pages::ROOM],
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
        pub fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
        pub fn fork() -> c_int;
        pub fn waitpid(child: c_int, status: *mut c_int, options: c_int) -> c_int;
    }
}

fn say(byte: u8) {
    // SAFETY: `run` got the port from ioperm before anything speaks. The host reads and writes the shared page while
    // this instruction runs, so the compiler is not told that it leaves memory alone.
    unsafe {
        std::arch::asm!("out dx, al", in("dx") PORT, in("al") byte, options(nostack, preserves_flags))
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

/// Counts a call made of the target, and whether the target took it.
pub fn called(accepted: bool) {
    // SAFETY: as in `cover`.
    if let Some(shared) = unsafe { SHARED.load(Ordering::Relaxed).as_ref() } {
        shared.block.calls.fetch_add(1, Ordering::Relaxed);
        let accepted = accepted.into();
        shared.block.accepted.fetch_add(accepted, Ordering::Relaxed);
    }
}

/// What a sanitizer found, told by it before it ends the process: `kind` goes
/// into the key, `text` after it.
pub fn found(kind: &str, text: &str) {
    // SAFETY: as in `cover`.
    if let Some(shared) = unsafe { SHARED.load(Ordering::Relaxed).as_ref() } {
        shared.ended.found(kind, text);
    }
}

/// Tells the host that the target crashed, and why; does not return. Only the
/// first to say so is heard.
pub fn crash(why: &str) -> ! {
    let shared = SHARED.load(Ordering::Relaxed);
    // SAFETY: `run` set the pointer to the huge page, and `crashed` is an atomic.
    if unsafe { &(*shared).crashed }.swap(1, Ordering::AcqRel) != 0 {
        loop {
            std::thread::sleep(Duration::MAX);
        }
    }
    // SAFETY: as above; the host reads the report only after CRASH, and `crashed` lets one thread here.
    let report = unsafe { &mut (*shared).report };
    let length = why.len().min(REPORT - 1);
    report[..length].copy_from_slice(&why.as_bytes()[..length]);
    report[length] = 0;
    say(CRASH);
    loop {
        std::hint::spin_loop();
    }
}

/// Waits for the end of the target's process and says why it ended.
fn watch(child: i32, shared: &Shared, kernel: Option<kernel::Log>) -> ! {
    // A task that hangs in the kernel after a report never ends: then the report is told from here. One that goes on
    // tells it by itself, long before this.
    if let (true, Ok(mut waits), Ok(mut log)) = (
        kernel.is_some(),
        kernel::Log::open(true),
        kernel::Log::open(false),
    ) {
        std::thread::spawn(move || {
            loop {
                waits.wait();
                std::thread::sleep(Duration::from_millis(200));
                if let Some(report) = log.report() {
                    crash(&report);
                }
            }
        });
    }
    let mut status = 0;
    // SAFETY: the status is written to a place that lives through the call.
    while unsafe { c::waitpid(child, &raw mut status, 0) } != child {}
    if shared.ready.load(Ordering::Acquire) == 0 {
        std::process::exit(1);
    }
    if let Some(report) = kernel.and_then(|mut log| log.report()) {
        crash(&report);
    }
    crash(&shared.ended.report(status))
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

/// Publishes the block and goes on in a child, which is the target's from here
/// on; the parent waits to tell the host of its end. With `kernel`, a report of
/// the guest's kernel is a crash too.
pub fn open(kernel: bool) -> io::Result<Turns> {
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
            calls: AtomicU32::new(0),
            accepted: AtomicU32::new(0),
            pages: range(std::mem::offset_of!(Shared, pages), 0),
        });
    }
    SHARED.store(shared, Ordering::Relaxed);
    println!("harness: the block is at guest-physical {base:#x}");
    io::stdout().flush()?;
    let log = match kernel {
        true => Some(kernel::Log::open(false)?),
        false => None,
    };
    // SAFETY: this process has one thread.
    match unsafe { c::fork() } {
        -1 => Err(Error::last_os_error()),
        0 => Ok(Turns {
            shared,
            base,
            taken: 0,
            log,
        }),
        // SAFETY: the page is mapped for as long as the program runs; what `watch` reads of it are atomics.
        child => watch(child, unsafe { &*shared }, log),
    }
}

/// The inputs, one after the other.
pub struct Turns {
    shared: *mut Shared,
    base: u64,
    taken: u32,
    log: Option<kernel::Log>,
}

impl Turns {
    /// Says READY: the target is where every input finds it.
    pub fn ready(&self) {
        if std::env::var_os("HARNESS_PAGES").is_some() {
            // SAFETY: nothing else has this part of the page, and the host reads the block after READY.
            unsafe {
                let size = pages::tell(&mut (*self.shared).pages, self.base);
                (*self.shared).block.pages.size = size.expect("the pages are told") as u64;
            }
        }
        // SAFETY: the page is mapped for as long as the program runs, and `ended` is atomics.
        unsafe { &(*self.shared).ended }.catch();
        // What the map has is of the inputs alone.
        // SAFETY: as above, and nothing else writes the map now.
        unsafe { (&raw mut (*self.shared).coverage).write_bytes(0, 1) };
        // SAFETY: as above.
        unsafe { &(*self.shared).ready }.store(1, Ordering::Release);
        self.base.to_le_bytes().into_iter().for_each(say);
        say(READY);
    }

    /// Waits for the next input.
    pub fn input(&mut self) -> &[u8] {
        // SAFETY: as in `ready`: these are atomics.
        let (length, turn) = unsafe { (&(*self.shared).block.length, &(*self.shared).block.turn) };
        // Without the pause instruction, on which a nested host may leave the guest each time.
        while turn.load(Ordering::Acquire) == self.taken {}
        self.taken = turn.load(Ordering::Relaxed);
        let length = (length.load(Ordering::Relaxed) as usize).min(INPUT);
        // SAFETY: the host writes the input only before it makes `turn` one more, and not again until DONE.
        unsafe { std::slice::from_raw_parts((&raw const (*self.shared).input).cast(), length) }
    }

    /// Says DONE, or CRASH if the kernel had something to report.
    pub fn done(&mut self) {
        if let Some(report) = self.log.as_mut().and_then(|log| log.report()) {
            crash(&report);
        }
        say(DONE);
    }
}

/// Runs the target that `start` makes on every input the host writes, for ever.
pub fn run<T: FnMut(&[u8])>(kernel: bool, start: impl FnOnce() -> io::Result<T>) -> io::Result<()> {
    let mut turns = open(kernel)?;
    let mut target = start()?;
    turns.ready();
    loop {
        target(turns.input());
        turns.done();
    }
}
