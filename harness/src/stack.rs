//! Where the target was when its process ended: its handlers note the signal and the frames in the shared page, and the
//! parent, whose own memory is sound, gives them names.

use std::ffi::{c_int, c_void};
use std::fmt::Write;
use std::sync::atomic::{AtomicI32, AtomicPtr, AtomicU8, AtomicU64, AtomicUsize, Ordering};

const FRAMES: usize = 32;
/// How many functions a key names.
const NAMED: usize = 4;
/// The signals a crash ends in: SIGILL, SIGTRAP, SIGABRT, SIGBUS, SIGFPE, SIGSEGV, SIGSYS.
const SIGNALS: [(c_int, &str); 7] = [
    (4, "SIGILL"),
    (5, "SIGTRAP"),
    (6, "SIGABRT"),
    (7, "SIGBUS"),
    (8, "SIGFPE"),
    (11, "SIGSEGV"),
    (31, "SIGSYS"),
];
/// Functions between what went wrong and the end of the process, which say nothing of it.
const BETWEEN: [&str; 12] = [
    "__pthread_kill_implementation",
    "__pthread_kill_internal",
    "__pthread_kill",
    "pthread_kill",
    "raise",
    "gsignal",
    "abort",
    "__assert_fail_base",
    "__assert_fail",
    "exit",
    "__run_exit_handlers",
    "__restore_rt",
];

/// In the shared page, all zeroes to begin with.
#[repr(C)]
pub struct Ended {
    signal: AtomicI32,
    /// The instruction the signal came at; 0 for a plain exit.
    at: AtomicU64,
    count: AtomicUsize,
    frames: [AtomicU64; FRAMES],
    /// What a sanitizer said, `kind` and a new line and its text; 0 ends it.
    found: [AtomicU8; 3072],
}

static ENDED: AtomicPtr<Ended> = AtomicPtr::new(std::ptr::null_mut());

#[repr(C)]
struct Action {
    handler: extern "C" fn(c_int, *const c_void, *const c_void),
    mask: [u64; 16],
    flags: c_int,
    restorer: usize,
}
const SA_SIGINFO: c_int = 4;
const SA_ONSTACK: c_int = 0x0800_0000;
const SA_NODEFER: c_int = 0x4000_0000;
const SA_RESETHAND: c_int = 0x8000_0000_u32.cast_signed();

#[repr(C)]
struct Stack {
    at: *mut c_void,
    flags: c_int,
    size: usize,
}
const STACK: usize = 128 << 10;

unsafe extern "C" {
    fn sigaction(signal: c_int, new: *const Action, old: *mut Action) -> c_int;
    fn sigaltstack(new: *const Stack, old: *mut Stack) -> c_int;
    fn raise(signal: c_int) -> c_int;
    fn atexit(handler: extern "C" fn()) -> c_int;
    // The unwinder that Rust's standard library links.
    fn _Unwind_Backtrace(
        each: extern "C" fn(*mut c_void, *mut c_void) -> c_int,
        with: *mut c_void,
    ) -> c_int;
    fn _Unwind_GetIP(context: *mut c_void) -> usize;
    static __ehdr_start: u8;
}

extern "C" fn each(context: *mut c_void, _: *mut c_void) -> c_int {
    // SAFETY: `catch` set the pointer to the shared page, never unmapped; the unwinder gives the context.
    let (ended, at) = unsafe { (&*ENDED.load(Ordering::Relaxed), _Unwind_GetIP(context)) };
    let count = ended.count.load(Ordering::Relaxed);
    if count == FRAMES {
        return 5; // _URC_END_OF_STACK
    }
    // One by one, so that what was seen stays if the unwinder itself goes wrong on a broken stack.
    ended.frames[count].store(at as u64, Ordering::Relaxed);
    ended.count.store(count + 1, Ordering::Relaxed);
    0
}

/// Notes where this thread is, the first time it is asked. The `signal` of a plain exit is -1.
fn note(signal: c_int, at: u64) {
    // SAFETY: as in `each`.
    let ended = unsafe { &*ENDED.load(Ordering::Relaxed) };
    // Not again for a crash of the handler's own: the first signal is the one that counts.
    if ended
        .signal
        .compare_exchange(0, signal, Ordering::Relaxed, Ordering::Relaxed)
        .is_ok()
    {
        ended.at.store(at, Ordering::Relaxed);
        // SAFETY: the callback takes what the unwinder gives it, and no more.
        unsafe { _Unwind_Backtrace(each, std::ptr::null_mut()) };
    }
}

extern "C" fn signalled(signal: c_int, _: *const c_void, context: *const c_void) {
    // The instruction pointer in ucontext_t: gregs[REG_RIP], 40 bytes and 16 registers in.
    // SAFETY: the kernel gives a handler with SA_SIGINFO a ucontext_t.
    note(signal, unsafe {
        context.byte_add(40 + 16 * 8).cast::<u64>().read()
    });
    // SAFETY: ends the process: SA_RESETHAND put the signal's own action back, and SA_NODEFER left it open.
    unsafe { raise(signal) };
}

extern "C" fn exiting() {
    note(-1, 0);
}

impl Ended {
    pub fn found(&self, kind: &str, text: &str) {
        let bytes = kind.bytes().chain(*b"\n").chain(text.bytes());
        for (place, byte) in self.found[..self.found.len() - 1].iter().zip(bytes) {
            place.store(byte, Ordering::Relaxed);
        }
    }

    /// From now on the end of this process is noted here.
    pub fn catch(&'static self) {
        ENDED.store((&raw const *self).cast_mut(), Ordering::Relaxed);
        // On a stack of its own, for a target that overflows its stack.
        let stack = Stack {
            at: Box::leak(vec![0u8; STACK].into_boxed_slice())
                .as_mut_ptr()
                .cast(),
            flags: 0,
            size: STACK,
        };
        let action = Action {
            handler: signalled,
            mask: [0; 16],
            flags: SA_SIGINFO | SA_ONSTACK | SA_NODEFER | SA_RESETHAND,
            restorer: 0,
        };
        // SAFETY: the stack is never freed, the action is glibc's struct sigaction, and the handlers are for this.
        unsafe {
            sigaltstack(&raw const stack, std::ptr::null_mut());
            for (signal, _) in SIGNALS {
                sigaction(signal, &raw const action, std::ptr::null_mut());
            }
            atexit(exiting);
        }
    }

    /// What to tell of a child that ended with `status`: the key, then the frames.
    pub fn report(&self, status: c_int) -> String {
        let first = self.signal.load(Ordering::Relaxed);
        let last = status & 0x7f;
        let how = match if first > 0 { first } else { last } {
            0 => format!("exit {}", (status >> 8) & 0xff),
            signal => SIGNALS
                .iter()
                .find(|(number, _)| *number == signal)
                .map_or(format!("signal {signal}"), |(_, name)| (*name).to_owned()),
        };
        let found: Vec<u8> = self
            .found
            .iter()
            .map(|byte| byte.load(Ordering::Relaxed))
            .take_while(|byte| *byte != 0)
            .collect();
        let found = String::from_utf8_lossy(&found);
        let (kind, text) = found.split_once('\n').unwrap_or_default();
        let how = if kind.is_empty() {
            how
        } else {
            kind.to_owned()
        };
        let count = self.count.load(Ordering::Relaxed).min(FRAMES);
        let frames: Vec<u64> = self.frames[..count]
            .iter()
            .map(|frame| frame.load(Ordering::Relaxed))
            .collect();
        let at = self.at.load(Ordering::Relaxed);
        // The handler's own frames come first; a plain exit has none to leave out but `exit` itself.
        let from = frames.iter().position(|frame| *frame == at).unwrap_or(0);
        let names = Names::read().unwrap_or_default();
        let (mut key, mut within) = (Vec::new(), true);
        let mut all = String::new();
        for (index, frame) in frames[from..].iter().enumerate() {
            // A return address may be the next function's first byte.
            let (name, offset) = names.of(if index == 0 && at != 0 {
                *frame
            } else {
                frame - 1
            });
            let _ = write!(all, "\n  {name}+{offset:#x}");
            // Below the target lies the harness, which called it.
            within &= key.is_empty() || !name.contains("harness");
            if within
                && key.len() < NAMED
                && !BETWEEN.contains(&name)
                && !["?", "harness", "__asan", "__sanitizer", "__interceptor"]
                    .iter()
                    .any(|part| name.contains(part))
            {
                key.push(name);
            }
        }
        match key.is_empty() {
            true => format!("{how}\n{text}"),
            false => format!("{how} in {}{all}\n{text}", key.join(" < ")),
        }
    }
}

/// The functions of this program, from the symbols of its own file: address, size and name, by address.
#[derive(Default)]
struct Names(Vec<(u64, u64, String)>);

impl Names {
    fn read() -> Option<Self> {
        let file = std::fs::read("/proc/self/exe").ok()?;
        let number = |at: usize, size: usize| {
            let bytes = file.get(at..at + size)?;
            Some(
                bytes
                    .iter()
                    .rev()
                    .fold(0, |all, byte| all << 8 | u64::from(*byte)) as usize,
            )
        };
        // Elf64_Ehdr: e_shoff, e_shnum; Elf64_Shdr: sh_type, sh_offset, sh_size, sh_link (elf(5)).
        let (sections, many) = (number(0x28, 8)?, number(0x3c, 2)?);
        let table = (0..many)
            .map(|index| sections + index * 64)
            .find(|at| number(at + 4, 4) == Some(2))?; // SHT_SYMTAB
        let (from, size) = (number(table + 24, 8)?, number(table + 32, 8)?);
        let strings = number(sections + number(table + 40, 4)? * 64 + 24, 8)?;
        let mut names: Vec<_> = (from..from + size)
            .step_by(24)
            .filter(|at| file[at + 4] & 0xf == 2) // STT_FUNC
            .filter_map(|at| {
                let name = file
                    .get(strings + number(at, 4)?..)?
                    .split(|byte| *byte == 0)
                    .next()?;
                let name = String::from_utf8_lossy(name).into_owned();
                Some((number(at + 8, 8)? as u64, number(at + 16, 8)? as u64, name))
            })
            .collect();
        names.sort();
        Some(Self(names))
    }

    fn of(&self, at: u64) -> (&str, u64) {
        // A program that may be loaded anywhere has its symbols from 0 on.
        let base = (&raw const __ehdr_start).addr() as u64;
        let at = match self.0.last() {
            Some((last, ..)) if *last < base => at.wrapping_sub(base),
            _ => at,
        };
        match self.0[..self.0.partition_point(|(start, ..)| *start <= at)].last() {
            // Some written in assembly have no size.
            Some((start, size, name)) if at - start < (*size).max(64) => (name, at - start),
            // In a library.
            _ => ("?", at),
        }
    }
}
