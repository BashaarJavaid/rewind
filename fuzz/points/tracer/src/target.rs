//! The target's process: the harness's block in its memory (harness/src/lib.rs), and ptrace(2).

use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::unix::fs::FileExt;
use std::time::{Duration, Instant};

use crate::Failure;
use crate::names::Names;

/// Where in the block the input's length and turn are.
const LENGTH: u64 = 56;
const TURN: u64 = 60;
const HUGE: u64 = 2 << 20;
/// What a crash ends in (harness/src/stack.rs, SIGNALS).
const CRASHES: [i32; 7] = [
    libc::SIGILL,
    libc::SIGTRAP,
    libc::SIGABRT,
    libc::SIGBUS,
    libc::SIGFPE,
    libc::SIGSEGV,
    libc::SIGSYS,
];
const FRAMES: usize = 32;

pub struct Stop {
    thread: i32,
    pub signal: i32,
}

pub struct Target {
    pub process: i32,
    /// The block in the process's memory; the parent, which tells of the target's end, has it at the same place.
    block: u64,
    memory: File,
    of_parent: File,
    program: String,
    maps: Vec<(u64, u64, u64, String)>,
    names: Names,
    /// The thread that is looked at: the main one until another crashes.
    thread: i32,
    /// The frame a sanitizer says it found the fault from.
    pub found: Option<u64>,
}

fn ptrace(request: libc::c_uint, thread: i32, data: usize) -> io::Result<()> {
    // SAFETY: none of the requests made with this writes to this process's memory, but for GETREGS, whose `data` is a
    // place for it.
    match unsafe { libc::ptrace(request, thread, 0usize, data) } {
        -1 => Err(io::Error::last_os_error()),
        _ => Ok(()),
    }
}

/// From, to, the offset in the file, and the file, of each part of a process's memory.
fn maps(process: i32) -> io::Result<Vec<(u64, u64, u64, String)>> {
    let maps = fs::read_to_string(format!("/proc/{process}/maps"))?;
    let part = |line: &str| {
        let words: Vec<&str> = line.split_whitespace().collect();
        let hex = |word: &str| u64::from_str_radix(word, 16).ok();
        let (from, to) = words.first()?.split_once('-')?;
        let name = words.get(5).copied().unwrap_or_default().to_owned();
        Some((hex(from)?, hex(to)?, hex(words.get(2)?)?, name))
    };
    Ok(maps.lines().filter_map(part).collect())
}

impl Target {
    /// The two processes that have the harness's huge page: the target is the other's child.
    pub fn find() -> Result<Self, Failure> {
        let mut found = Vec::new();
        for entry in fs::read_dir("/proc")? {
            let name = entry?.file_name();
            let Some(process) = name.to_str().and_then(|name| name.parse::<i32>().ok()) else {
                continue;
            };
            let block = maps(process).unwrap_or_default().into_iter();
            let mut block = block.filter(|(.., name)| name == "/anon_hugepage");
            if let Some((from, ..)) = block.next() {
                found.push((process, from));
            }
        }
        let parent = |process: i32| {
            let stat = fs::read_to_string(format!("/proc/{process}/stat")).ok()?;
            let after = stat.rsplit_once(')')?.1;
            after.split_whitespace().nth(1)?.parse::<i32>().ok()
        };
        let (process, block, parent) = found
            .iter()
            .find_map(|(process, block)| {
                let parent = parent(*process)?;
                let is = found.iter().any(|(other, _)| *other == parent);
                is.then_some((*process, *block, parent))
            })
            .ok_or("no target waits here")?;
        let memory = |process: i32| {
            let path = format!("/proc/{process}/mem");
            OpenOptions::new().read(true).write(true).open(path)
        };
        let this = Self {
            process,
            block,
            memory: memory(process)?,
            of_parent: memory(parent)?,
            program: fs::read_link(format!("/proc/{process}/exe"))?
                .to_string_lossy()
                .into_owned(),
            maps: maps(process)?,
            names: Names::read(&fs::read(format!("/proc/{process}/exe"))?).unwrap_or_default(),
            thread: process,
            found: None,
        };
        if this.read(block, 8)? != b"rewind01" {
            return Err("no harness's block in the target's huge page".into());
        }
        Ok(this)
    }

    pub fn read(&self, at: u64, size: usize) -> Result<Vec<u8>, Failure> {
        let mut bytes = vec![0; size];
        self.memory.read_exact_at(&mut bytes, at)?;
        Ok(bytes)
    }

    fn number(&self, at: u64) -> Result<u64, Failure> {
        let bytes = self.read(at, 8)?;
        Ok(u64::from_le_bytes(bytes.try_into().expect("8 bytes")))
    }

    /// Where a part of the block is, by its place in the block's list: 0 the input, 1 the map, 2 the report. The
    /// block has guest-physical addresses, and the page is one unbroken range of them.
    fn part(&self, number: u64) -> Result<(u64, usize), Failure> {
        let at = self.block + 8 + 16 * number;
        let (physical, size) = (self.number(at)?, self.number(at + 8)?);
        Ok((self.block + physical % HUGE, size as usize))
    }

    pub fn clear(&self) -> Result<(), Failure> {
        let (at, size) = self.part(1)?;
        Ok(self.memory.write_all_at(&vec![0; size], at)?)
    }

    /// Gives the target its next input, as the host does.
    pub fn give(&self, input: &[u8]) -> Result<(), Failure> {
        let (at, size) = self.part(0)?;
        if input.len() > size {
            return Err("the input does not fit".into());
        }
        self.memory.write_all_at(input, at)?;
        let length = (input.len() as u32).to_le_bytes();
        self.memory.write_all_at(&length, self.block + LENGTH)?;
        let turn = self.read(self.block + TURN, 4)?;
        let turn = u32::from_le_bytes(turn.try_into().expect("4 bytes")) + 1;
        Ok(self
            .memory
            .write_all_at(&turn.to_le_bytes(), self.block + TURN)?)
    }

    /// What the harness reported of the crash, once it did. The target is gone then.
    pub fn report(&self) -> Result<String, Failure> {
        let mut bytes = vec![0; 4096];
        let at = |number: u64| -> io::Result<u64> {
            let mut word = [0; 8];
            self.of_parent
                .read_exact_at(&mut word, self.block + number)?;
            Ok(u64::from_le_bytes(word))
        };
        self.of_parent
            .read_exact_at(&mut bytes, self.block + at(8 + 16 * 2)? % HUGE)?;
        let bytes = bytes.split(|byte| *byte == 0).next().unwrap_or_default();
        Ok(String::from_utf8_lossy(bytes).into_owned())
    }

    /// Attaches to every thread, and holds the main one.
    pub fn attach(&mut self) -> Result<(), Failure> {
        let options = libc::PTRACE_O_TRACECLONE as usize;
        for thread in fs::read_dir(format!("/proc/{}/task", self.process))? {
            let thread = thread?.file_name();
            let thread = thread.to_str().and_then(|name| name.parse().ok());
            ptrace(libc::PTRACE_SEIZE, thread.ok_or("a thread")?, options)?;
        }
        ptrace(libc::PTRACE_INTERRUPT, self.process, 0)?;
        self.wait(self.process, None)?;
        Ok(())
    }

    /// The status of the next thread that stops or ends; none when none did in time.
    fn wait(&self, thread: i32, within: Option<Duration>) -> Result<Option<(i32, i32)>, Failure> {
        let since = Instant::now();
        loop {
            let mut status = 0;
            let flags = libc::__WALL | if within.is_some() { libc::WNOHANG } else { 0 };
            // SAFETY: the status is written to a place that lives through the call.
            match unsafe { libc::waitpid(thread, &raw mut status, flags) } {
                -1 => return Err(io::Error::last_os_error().into()),
                0 if within.is_some_and(|within| since.elapsed() > within) => return Ok(None),
                0 => std::thread::sleep(Duration::from_millis(5)),
                thread => return Ok(Some((thread, status))),
            }
        }
    }

    /// Lets the target run until a signal that a crash ends in, which it is held at.
    pub fn run(&mut self, within: Option<Duration>) -> Result<Option<Stop>, Failure> {
        ptrace(libc::PTRACE_CONT, self.process, 0)?;
        loop {
            let Some((thread, status)) = self.wait(-1, within)? else {
                return Ok(None);
            };
            if !libc::WIFSTOPPED(status) {
                if thread == self.process {
                    return Err("the target ended without a signal".into());
                }
                continue;
            }
            // Above the signal is ptrace's own event: a new thread, or the stop of one attached to.
            let signal = libc::WSTOPSIG(status);
            let event = status >> 16 != 0;
            if !event && CRASHES.contains(&signal) {
                self.thread = thread;
                return Ok(Some(Stop { thread, signal }));
            }
            let signal = if event { 0 } else { signal as usize };
            ptrace(libc::PTRACE_CONT, thread, signal)?;
        }
    }

    /// Gives the target the signal it was held at, and every other, until it ended.
    pub fn end(&self, stop: Stop) -> Result<(), Failure> {
        ptrace(libc::PTRACE_CONT, stop.thread, stop.signal as usize)?;
        let mut ended = BTreeSet::new();
        while !ended.contains(&self.process) {
            let Some((thread, status)) = self.wait(-1, None)? else {
                break;
            };
            if libc::WIFSTOPPED(status) {
                let event = status >> 16 != 0;
                let signal = if event {
                    0
                } else {
                    libc::WSTOPSIG(status) as usize
                };
                // A thread may be gone by now.
                let _ = ptrace(libc::PTRACE_CONT, thread, signal);
            } else {
                ended.insert(thread);
            }
        }
        Ok(())
    }

    fn state(&self) -> Result<libc::user_regs_struct, Failure> {
        // SAFETY: the registers are plain numbers.
        let mut registers: libc::user_regs_struct = unsafe { std::mem::zeroed() };
        ptrace(
            libc::PTRACE_GETREGS,
            self.thread,
            (&raw mut registers).addr(),
        )?;
        Ok(registers)
    }

    pub fn registers(&self) -> Result<String, Failure> {
        let r = self.state()?;
        Ok(format!(
            "rip {:016x}  rsp {:016x}  rbp {:016x}  flags {:x}\n\
             rax {:016x}  rbx {:016x}  rcx {:016x}  rdx {:016x}\n\
             rsi {:016x}  rdi {:016x}  r8  {:016x}  r9  {:016x}\n\
             r10 {:016x}  r11 {:016x}  r12 {:016x}  r13 {:016x}\n\
             r14 {:016x}  r15 {:016x}",
            r.rip,
            r.rsp,
            r.rbp,
            r.eflags,
            r.rax,
            r.rbx,
            r.rcx,
            r.rdx,
            r.rsi,
            r.rdi,
            r.r8,
            r.r9,
            r.r10,
            r.r11,
            r.r12,
            r.r13,
            r.r14,
            r.r15
        ))
    }

    /// Where the thread went wrong, or else is, and what called that, by the frame pointers that the target is built with.
    pub fn frames(&self) -> Result<Vec<String>, Failure> {
        let state = self.state()?;
        let (mut frames, mut at) = match self.found {
            // The frame is of the sanitizer's own check, which the function at fault called.
            Some(frame) => (Vec::new(), frame),
            None => (vec![self.place(state.rip)], state.rbp),
        };
        while frames.len() < FRAMES {
            let (Ok(next), Ok(back)) = (self.number(at), self.number(at + 8)) else {
                break;
            };
            if self
                .maps
                .iter()
                .all(|(from, to, ..)| !(*from..*to).contains(&back))
            {
                break;
            }
            // A return address may be the next function's first byte.
            frames.push(self.place(back - 1));
            if next <= at {
                break;
            }
            at = next;
        }
        Ok(frames)
    }

    fn place(&self, at: u64) -> String {
        let Some((from, _, offset, name)) = self
            .maps
            .iter()
            .find(|(from, to, ..)| (*from..*to).contains(&at))
        else {
            return format!("{at:#x}");
        };
        let base = self.maps.iter().find(|(.., name)| *name == self.program);
        if *name == self.program
            && let Some((function, into)) = self.names.of(at - base.map_or(0, |(from, ..)| *from))
        {
            return format!("{function}+{into:#x}");
        }
        let name = name.rsplit('/').next().unwrap_or_default();
        format!("{name}+{:#x}", at - from + offset)
    }
}
