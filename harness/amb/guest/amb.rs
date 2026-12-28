//! Two calls that make a program a search, in a Virtax machine whose host runs `harness/amb` beside it.
//! `guess` returns a number; `fail` has the whole machine, its files, processes and clocks, go back to the latest
//! `guess`, which returns the next number then.
//!
//! What the host does for it: it marks the machine at the first `guess` alone, and puts it back there at each `fail`. The
//! way from there to the latest `guess` is run again with the same answers, not restored. So this is right only for a
//! program that asks the same questions when it is given the same answers.
//!
//! Needs root, for the port and for the address of the block. One thread asks.

use std::arch::asm;
use std::ffi::{c_int, c_long, c_ulong, c_void};
use std::os::unix::fs::FileExt;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};

/// The VMM's harness port (worker/vmm/src/vm/harness.rs), and what is said there: the block's guest-physical address as 8
/// bytes, the lowest first, before the first GUESS; GUESS; FAIL.
const PORT: u16 = 0x700;
const GUESS: u8 = 0x10;
const FAIL: u8 = 0x11;

/// What the host reads and writes: `n` is the guess's, and `turn` goes up by one once `answer` is there.
#[repr(C)]
struct Block {
    magic: [u8; 8],
    n: AtomicU32,
    answer: AtomicU32,
    turn: AtomicU32,
}

const HUGE: usize = 2 << 20;
const READ_WRITE: c_int = 3;
/// MAP_SHARED, MAP_ANONYMOUS and MAP_HUGETLB: the kernel moves no huge page, so the address stays.
const FLAGS: c_int = 0x01 | 0x20 | 0x40000;

unsafe extern "C" {
    fn ioperm(from: c_ulong, count: c_ulong, on: c_int) -> c_int;
    fn mmap(
        at: *mut c_void,
        size: usize,
        prot: c_int,
        flags: c_int,
        fd: c_int,
        offset: c_long,
    ) -> *mut c_void;
}

fn say(byte: u8) {
    // SAFETY: `open` got the port. The host changes the block while this instruction runs, so the compiler is not told
    // that it leaves memory alone.
    unsafe { asm!("out dx, al", in("dx") PORT, in("al") byte, options(nostack, preserves_flags)) }
}

fn open() -> &'static Block {
    // SAFETY: takes no pointer.
    let got = unsafe { ioperm(PORT.into(), 1, 1) };
    assert_eq!(got, 0, "the harness port needs root");
    let there: u8;
    // SAFETY: the port was just got.
    unsafe { asm!("in al, dx", in("dx") PORT, out("al") there, options(nomem, nostack)) };
    assert_ne!(there, 0xff, "this machine's VMM has no harness port");
    std::fs::write("/proc/sys/vm/nr_hugepages", "1").expect("a huge page is set aside");
    // SAFETY: a new mapping, placed by the kernel.
    let at = unsafe { mmap(std::ptr::null_mut(), HUGE, READ_WRITE, FLAGS, -1, 0) };
    assert!(at.addr() != usize::MAX, "a huge page");
    let block: *mut Block = at.cast();
    // SAFETY: the mapping is larger than a Block, writable, and nothing else has it yet; it is never unmapped.
    let block = unsafe {
        block.write(Block {
            magic: *b"rewindam",
            n: AtomicU32::new(0),
            answer: AtomicU32::new(0),
            turn: AtomicU32::new(0),
        });
        &*block
    };
    // The frame's number (docs.kernel.org/admin-guide/mm/pagemap.html).
    let mut entry = [0; 8];
    std::fs::File::open("/proc/self/pagemap")
        .and_then(|map| map.read_exact_at(&mut entry, (at.addr() / 4096 * 8) as u64))
        .expect("pagemap is read");
    let frame = u64::from_le_bytes(entry) & ((1 << 55) - 1);
    assert_ne!(frame, 0, "pagemap shows frames to root alone");
    (frame * 4096).to_le_bytes().into_iter().for_each(say);
    block
}

/// A number from 0 to `n`-1: 0 first, and one more each time that a `fail` comes back here.
pub fn guess(n: u32) -> u32 {
    static BLOCK: OnceLock<&Block> = OnceLock::new();
    let block = BLOCK.get_or_init(open);
    let turn = block.turn.load(Ordering::Relaxed);
    block.n.store(n, Ordering::Release);
    say(GUESS);
    while block.turn.load(Ordering::Acquire) == turn {}
    block.answer.load(Ordering::Relaxed)
}

/// Goes back to the latest `guess`.
pub fn fail() -> ! {
    say(FAIL);
    loop {
        std::hint::spin_loop();
    }
}
