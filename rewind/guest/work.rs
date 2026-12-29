//! What a machine does while it is marked and rewound, each a program that
//! goes on until it is ended and counts its rounds in /tmp/NAME:
//!
//!   work timer    sleeps a millisecond at a time and checks the clock
//!   work alloc    takes memory, fills it, checks it and gives it back
//!   work wide     reads more of a device at once than the 8 bytes KVM hands out, and again and again
//!   work chat     opens a stream to the host, which refuses it
//!
//! and what a test has it do once:
//!
//!   work poke     sets the clock's index, the PCI address, a serial register and a PIC's
//!   work listen   takes one stream from the host and says nothing, until it ends
//!   work msr INDEX FLIP    flips bits of an MSR, both in hexadecimal
//!   work spoil DEVICE      starts a virtio device nobody drives on a queue outside memory
//!   work eject             gives the machine's first processor back, as if it were unplugged
//!   work reset DEVICE      resets a virtio device and starts it as its driver had, which does not know
//!   work ready DEVICE      as reset, but does not start it: `work start DEVICE` does
//!   work stop DEVICE       takes DRIVER_OK back from a device and does not reset it
//!   work read DISK TIMES   reads the first sector of a disk, each time by a request of its own

use std::arch::asm;
use std::ffi::{c_int, c_long, c_uint, c_ulong, c_void};
use std::io::Write;
use std::time::{Duration, Instant, SystemTime};

const VSOCK: c_int = 40;
const HOST: c_uint = 2;
const ANY: c_uint = u32::MAX;
const INIT_PORT: c_uint = 7410;

#[repr(C)]
struct Address {
    family: u16,
    zero: u16,
    port: c_uint,
    cid: c_uint,
    rest: [u8; 4],
}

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
    fn munmap(at: *mut c_void, size: usize) -> c_int;
    fn socket(family: c_int, kind: c_int, protocol: c_int) -> c_int;
    fn connect(socket: c_int, address: *const Address, size: c_uint) -> c_int;
    fn bind(socket: c_int, address: *const Address, size: c_uint) -> c_int;
    fn listen(socket: c_int, backlog: c_int) -> c_int;
    fn accept(socket: c_int, address: *mut c_void, size: *mut c_uint) -> c_int;
    fn read(file: c_int, into: *mut c_void, size: usize) -> isize;
    fn close(file: c_int) -> c_int;
}

fn address(cid: c_uint, port: c_uint) -> Address {
    Address {
        family: VSOCK as u16,
        zero: 0,
        port,
        cid,
        rest: [0; 4],
    }
}

/// Does `round` again and again, and counts how often in /tmp/`name`.
fn count(name: &str, every: u64, mut round: impl FnMut(u64) -> Result<(), String>) {
    let path = format!("/tmp/{name}");
    for done in 1u64.. {
        if let Err(wrong) = round(done) {
            let mut errors = std::fs::File::options()
                .append(true)
                .create(true)
                .open("/tmp/errors")
                .expect("/tmp/errors");
            writeln!(errors, "{name}, round {done}: {wrong}").expect("/tmp/errors");
        }
        if done % every == 0 {
            std::fs::write(&path, format!("{done}\n")).expect("a count");
        }
    }
}

fn timer() {
    let nap = Duration::from_millis(1);
    let mut wall = SystemTime::now();
    count("timer", 10, |_| {
        let before = Instant::now();
        std::thread::sleep(nap);
        let slept = before.elapsed();
        let now = SystemTime::now();
        let back = now < wall;
        wall = now;
        match () {
            () if slept < nap => Err(format!("slept {slept:?}")),
            () if slept > Duration::from_secs(1) => Err(format!("slept {slept:?}")),
            () if back => Err("the wall clock went back".into()),
            () => Ok(()),
        }
    });
}

fn alloc() {
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    count("alloc", 1, |round| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        let words = (64 + seed as usize % 960) * 512;
        let whole = unsafe {
            let at = mmap(std::ptr::null_mut(), words * 8, 3, 0x22, -1, 0);
            if at.addr() as isize == -1 {
                return Err("no memory".into());
            }
            let memory = std::slice::from_raw_parts_mut(at.cast::<u64>(), words);
            for (index, word) in memory.iter_mut().enumerate() {
                std::ptr::write_volatile(word, seed ^ index as u64);
            }
            let whole = memory
                .iter()
                .enumerate()
                .all(|(index, word)| std::ptr::read_volatile(word) == seed ^ index as u64);
            munmap(at, words * 8);
            whole
        };
        if round % 8 == 0 {
            std::thread::sleep(Duration::from_millis(2));
        }
        whole
            .then_some(())
            .ok_or_else(|| "its memory is torn".into())
    });
}

/// Reads the first 16 bytes of a disk's configuration, its size and more, by
/// one instruction and by one that repeats.
fn wide() {
    use std::os::fd::AsRawFd;
    let devices = std::fs::read_dir("/sys/bus/pci/devices").expect("the devices");
    let disk = devices
        .map(|device| device.expect("a device").path())
        .find(|device| {
            std::fs::read_to_string(device.join("class"))
                .is_ok_and(|class| class.starts_with("0x0180"))
        })
        .expect("a disk");
    let bar = std::fs::File::open(disk.join("resource0")).expect("the BAR");
    let at = unsafe { mmap(std::ptr::null_mut(), 0x4000, 1, 1, bar.as_raw_fd(), 0) };
    assert_ne!(at.addr() as isize, -1, "it is mapped");
    let read = || unsafe {
        let from = at.byte_add(0x2000);
        let (mut once, mut parts) = ([0u64; 2], [0u64; 2]);
        asm!("movups xmm0, [{}]", "movups [{}], xmm0", in(reg) from, in(reg) &mut once, out("xmm0") _);
        asm!("rep movsq", inout("rsi") from => _, inout("rdi") &mut parts => _, inout("rcx") 2 => _);
        [once, parts]
    };
    let first = read();
    count("wide", 100, |_| match read() {
        again if again == first => Ok(()),
        again => Err(format!("read {again:x?}, not {first:x?}")),
    });
}

fn chat() {
    count("chat", 1, |_| {
        let refused = unsafe {
            let stream = socket(VSOCK, 1, 0);
            let refused = connect(stream, &address(HOST, 9), 16) != 0;
            close(stream);
            refused
        };
        std::thread::sleep(Duration::from_millis(3));
        refused
            .then_some(())
            .ok_or_else(|| "the host took a stream".into())
    });
}

fn poke() {
    unsafe {
        assert_eq!(
            ioperm(0x70, 1, 1) | ioperm(0x3ff, 1, 1) | ioperm(0xcf8, 4, 1) | ioperm(0x4d0, 1, 1),
            0,
            "ioperm"
        );
        asm!("out dx, al", in("dx") 0x70u16, in("al") 0x32u8);
        asm!("out dx, al", in("dx") 0x3ffu16, in("al") 0x5au8);
        // The first PIC's trigger mode of line 7, which nothing has.
        let mut modes: u8;
        asm!("in al, dx", in("dx") 0x4d0u16, out("al") modes);
        asm!("out dx, al", in("dx") 0x4d0u16, in("al") modes | 0x80);
        asm!("out dx, eax", in("dx") 0xcf8u16, in("eax") 0x8000_5a00u32);
    }
    println!("poked");
}

fn hold() {
    unsafe {
        let listener = socket(VSOCK, 1, 0);
        assert_eq!(bind(listener, &address(ANY, INIT_PORT), 16), 0, "bind");
        assert_eq!(listen(listener, 1), 0, "listen");
        std::fs::write("/tmp/listen", "0").expect("a count");
        let stream = accept(listener, std::ptr::null_mut(), std::ptr::null_mut());
        std::fs::write("/tmp/listen", "1").expect("a count");
        let mut bytes = [0u8; 4096];
        while read(stream, bytes.as_mut_ptr().cast(), bytes.len()) > 0 {}
        close(stream);
        std::fs::write("/tmp/listen", "2").expect("a count");
    }
}

fn msr(index: &str, flip: &str) {
    use std::os::unix::fs::FileExt;
    let number = |word: &str| u64::from_str_radix(word, 16).expect("a hexadecimal number");
    let mut options = std::fs::File::options();
    let msrs = options.read(true).write(true).open("/dev/cpu/0/msr");
    let msrs = msrs.expect("the MSRs");
    let mut value = [0; 8];
    let index = number(index);
    msrs.read_exact_at(&mut value, index).expect("it is read");
    let value = u64::from_le_bytes(value) ^ number(flip);
    msrs.write_all_at(&value.to_le_bytes(), index)
        .expect("it is written");
    println!("{value:#x}");
}

/// By the common configuration of virtio 1.2, 4.1.4.3, at the start of the
/// device's first BAR.
fn spoil(device: &str) {
    use std::os::fd::AsRawFd;
    let mut options = std::fs::File::options();
    let bar = options
        .read(true)
        .write(true)
        .open(format!("{device}/resource0"))
        .expect("the BAR");
    unsafe {
        let at = mmap(std::ptr::null_mut(), 4096, 3, 1, bar.as_raw_fd(), 0);
        assert_ne!(at.addr() as isize, -1, "it is mapped");
        let status = at.byte_add(20).cast::<u8>();
        status.write_volatile(0);
        status.write_volatile(1 | 2);
        at.byte_add(22).cast::<u16>().write_volatile(0);
        at.byte_add(32).cast::<u32>().write_volatile(0);
        at.byte_add(36).cast::<u32>().write_volatile(0x7000);
        at.byte_add(28).cast::<u16>().write_volatile(1);
        status.write_volatile(1 | 2 | 8 | 4);
        println!("status {:#x}", status.read_volatile());
    }
}

/// By the register of the processor in the window that the machine's ACPI
/// tables name.
fn eject() {
    use std::os::fd::AsRawFd;
    let mut options = std::fs::File::options();
    let memory = options.read(true).write(true).open("/dev/mem");
    let memory = memory.expect("the memory");
    unsafe {
        let at = mmap(
            std::ptr::null_mut(),
            4096,
            3,
            1,
            memory.as_raw_fd(),
            0xe010_1000,
        );
        assert_ne!(at.addr() as isize, -1, "it is mapped");
        at.cast::<u32>().write_volatile(8);
    }
}

/// Resets a device of one queue and starts it again as it was, by the layout
/// `spoil` goes by. It begins its ring at 0, so it is asked again for all that
/// its driver had put there.
fn reset(device: &str) {
    ready(device);
    start(device);
}

/// The registers of a virtio device.
fn registers(device: &str) -> *mut c_void {
    use std::os::fd::AsRawFd;
    let mut options = std::fs::File::options();
    let bar = options.read(true).write(true);
    let bar = bar.open(format!("{device}/resource0")).expect("the BAR");
    let at = unsafe { mmap(std::ptr::null_mut(), 0x4000, 3, 1, bar.as_raw_fd(), 0) };
    assert_ne!(at.addr() as isize, -1, "it is mapped");
    at
}

/// Sets DRIVER_OK, and has the device look at its queue.
fn start(device: &str) {
    let at = registers(device);
    unsafe {
        let status = at.byte_add(20).cast::<u8>();
        status.write_volatile(1 | 2 | 8 | 4);
        at.byte_add(0x3000).cast::<u16>().write_volatile(0);
        println!("status {:#x}", status.read_volatile());
    }
}

/// Takes DRIVER_OK back, once the device had time for what it was asked.
fn stop(device: &str) {
    std::thread::sleep(Duration::from_millis(200));
    let at = registers(device);
    unsafe {
        let status = at.byte_add(20).cast::<u8>();
        status.write_volatile(1 | 2 | 8);
        println!("status {:#x}", status.read_volatile());
    }
}

fn ready(device: &str) {
    let at = registers(device);
    unsafe {
        let status = at.byte_add(20).cast::<u8>();
        let half = |from| at.byte_add(from).cast::<u16>();
        let word = |from| at.byte_add(from).cast::<u32>();
        let selects = [0, 8].map(|from| (word(from), word(from).read_volatile()));
        let features = [0, 1].map(|select| {
            word(8).write_volatile(select);
            (select, word(12).read_volatile())
        });
        half(22).write_volatile(0);
        let halves = [16, 24, 26].map(|from| (half(from), half(from).read_volatile()));
        let rings = [32, 36, 40, 44, 48, 52].map(|from| (word(from), word(from).read_volatile()));
        status.write_volatile(0);
        status.write_volatile(1 | 2);
        for (select, value) in features {
            word(8).write_volatile(select);
            word(12).write_volatile(value);
        }
        status.write_volatile(1 | 2 | 8);
        halves
            .iter()
            .for_each(|(at, value)| at.write_volatile(*value));
        rings
            .iter()
            .for_each(|(at, value)| at.write_volatile(*value));
        half(28).write_volatile(1);
        selects
            .iter()
            .for_each(|(at, value)| at.write_volatile(*value));
    }
}

fn read_disk(disk: &str, times: &str) {
    use std::os::unix::fs::{FileExt, OpenOptionsExt};
    #[repr(align(4096))]
    struct Sector([u8; 512]);
    const O_DIRECT: c_int = 0x4000;
    let mut options = std::fs::File::options();
    let disk = options.read(true).custom_flags(O_DIRECT).open(disk);
    let (disk, mut sector) = (disk.expect("the disk"), Sector([0; 512]));
    let times = times.parse::<u32>().expect("TIMES");
    for _ in 0..times {
        disk.read_exact_at(&mut sector.0, 0).expect("it is read");
    }
    println!("{times} reads");
}

fn main() {
    let word = |at| std::env::args().nth(at).expect("another word");
    match std::env::args().nth(1).as_deref() {
        Some("timer") => timer(),
        Some("alloc") => alloc(),
        Some("wide") => wide(),
        Some("chat") => chat(),
        Some("poke") => poke(),
        Some("listen") => hold(),
        Some("msr") => msr(&word(2), &word(3)),
        Some("spoil") => spoil(&word(2)),
        Some("eject") => eject(),
        Some("reset") => reset(&word(2)),
        Some("ready") => ready(&word(2)),
        Some("start") => start(&word(2)),
        Some("stop") => stop(&word(2)),
        Some("read") => read_disk(&word(2), &word(3)),
        _ => panic!("work timer|alloc|wide|chat|poke|listen|msr|spoil|eject|reset|ready|start|stop|read"),
    }
}
