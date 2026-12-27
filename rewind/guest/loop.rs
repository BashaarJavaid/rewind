//! What runs in the machine that is rewound: a program that dirties a number
//! of pages each time round and tells the host, through the harness port, what
//! it found when it began. It has no idea that it is rewound: every time
//! round it checks that all it wrote last time is still there, whole.
//!
//!   loop PAGES SPIN_US

use std::arch::asm;
use std::ffi::{c_int, c_long, c_uint, c_ulong, c_void};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

const PORT: u16 = 0x700;
/// The slave PIC's mask: every line of it is masked and none is wired, so any
/// value is harmless, and it is state of an interrupt chip that changes.
const PIC_MASK: u16 = 0xa1;
const PAGE: usize = 4096;
const BROKEN: u8 = 0x03;

unsafe extern "C" {
    fn ioperm(from: c_ulong, count: c_ulong, on: c_int) -> c_int;
    fn mmap(
        at: *mut c_void,
        size: usize,
        prot: c_int,
        flags: c_int,
        fd: c_int,
        from: c_long,
    ) -> *mut c_void;
    fn mlockall(flags: c_int) -> c_int;
    fn memfd_create(name: *const i8, flags: c_uint) -> c_int;
    fn ftruncate(fd: c_int, size: c_long) -> c_int;
}

const READ_WRITE: c_int = 3;
const SHARED: c_int = 1;
const FIXED: c_int = 0x10;
const PRIVATE_ANONYMOUS_POPULATED: c_int = 0x2 | 0x20 | 0x8000;

fn say(port: u16, byte: u8) {
    unsafe { asm!("out dx, al", in("dx") port, in("al") byte, options(nomem, nostack)) }
}

fn hear(port: u16) -> u8 {
    let byte;
    unsafe { asm!("in al, dx", in("dx") port, out("al") byte, options(nomem, nostack)) }
    byte
}

fn main() {
    let mut arguments = std::env::args()
        .skip(1)
        .map(|word| word.parse::<u64>().expect("a number"));
    let pages = arguments.next().expect("PAGES") as usize;
    let spin = Duration::from_micros(arguments.next().expect("SPIN_US"));

    let (area, window, file) = unsafe {
        assert_eq!(ioperm(PORT.into(), 1, 1), 0, "the harness port");
        assert_eq!(ioperm(PIC_MASK.into(), 1, 1), 0, "the PIC's port");
        let area = mmap(
            std::ptr::null_mut(),
            pages * PAGE,
            READ_WRITE,
            PRIVATE_ANONYMOUS_POPULATED,
            -1,
            0,
        );
        let file = memfd_create(c"window".as_ptr().cast(), 0);
        assert_eq!(ftruncate(file, 2 * PAGE as c_long), 0);
        let window = mmap(std::ptr::null_mut(), PAGE, READ_WRITE, SHARED, file, 0);
        assert!(area.addr() as isize != -1 && window.addr() as isize != -1);
        assert_eq!(mlockall(3), 0, "mlockall");
        (area.cast::<u64>(), window.cast::<u64>(), file)
    };
    let word = |page: usize| unsafe { area.byte_add(page * PAGE) };
    // The window shows one page of the file or the other, by the count: the
    // same address, another translation.
    let show = |count: u64| unsafe {
        let at = mmap(
            window.cast(),
            PAGE,
            READ_WRITE,
            SHARED | FIXED,
            file,
            ((count & 1) * PAGE as u64) as c_long,
        );
        assert_eq!(at, window.cast());
    };
    for side in [1u64, 0] {
        show(side);
        unsafe { window.write_volatile(side) };
    }
    let mut count = 0u64;
    let write = |count: u64| {
        // One fault a page: the swap that writes it tells what was there.
        let whole = (0..pages).fold(true, |whole, page| {
            let old = unsafe { AtomicU64::from_ptr(word(page)) }.swap(count, Ordering::Relaxed);
            whole & (old == count.saturating_sub(1))
        });
        show(count);
        say(PIC_MASK, count as u8);
        whole
    };
    write(count);
    println!(
        "rewind-guest: {pages} pages, {} us between",
        spin.as_micros()
    );
    std::thread::sleep(Duration::from_secs(3));
    loop {
        // The host marks and rewinds in here, or anywhere when there is no wait.
        let since = Instant::now();
        while since.elapsed() < spin {
            std::hint::spin_loop();
        }
        let kept = unsafe { window.read_volatile() } == count & 1 && hear(PIC_MASK) == count as u8;
        count += 1;
        let whole = write(count) && kept;
        say(
            PORT,
            if whole {
                0x80 | (count & 0x7f) as u8
            } else {
                BROKEN
            },
        );
    }
}
