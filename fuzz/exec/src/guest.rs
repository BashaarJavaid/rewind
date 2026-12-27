//! The harness's block in guest memory, mapped here: an input is written, and a report read, with no order to the VMM.
//! The block is harness/src/lib.rs's, and targets/try reads it in the same way.

use std::os::fd::AsRawFd;
use std::sync::atomic::{AtomicU32, Ordering};

use virtax_host_module::{Memory, MemoryName};

/// Where in the block the input's length and turn are.
const LENGTH: u64 = 56;
const TURN: u64 = 60;

/// A machine's memory, mapped beside the VMM's own mapping of it: a memory of the host module may be taken more than
/// once. Guest-physical addresses are offsets in it below 3 GiB (worker/vmm/src/vm/arch/x86_64/layout.rs, `ram`).
struct Mapped {
    at: *mut u8,
    size: u64,
    _memory: Memory,
}

impl Mapped {
    fn take(name: &MemoryName) -> Result<Self, String> {
        let memory = Memory::take(name)
            .map_err(|error| format!("the host module: {error}"))?
            .map_err(|refused| format!("the machine's memory: {refused:?}"))?;
        let size = memory.size().0;
        // SAFETY: a new mapping, placed by the kernel.
        let at = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                size as usize,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                memory.file().as_raw_fd(),
                0,
            )
        };
        if at == libc::MAP_FAILED {
            return Err(format!(
                "the machine's memory: {}",
                std::io::Error::last_os_error()
            ));
        }
        Ok(Self {
            at: at.cast(),
            size,
            _memory: memory,
        })
    }

    fn part(&self, at: u64, size: usize) -> *mut u8 {
        assert!(
            at + size as u64 <= self.size,
            "{at:#x} is in the machine's memory"
        );
        // SAFETY: inside the mapping.
        unsafe { self.at.add(at as usize) }
    }

    fn read(&self, at: u64, size: usize) -> Vec<u8> {
        let mut bytes = vec![0; size];
        // SAFETY: `part` checks the range, and the harness leaves it alone until its next turn.
        unsafe { self.part(at, size).copy_to(bytes.as_mut_ptr(), size) };
        bytes
    }

    fn write(&self, at: u64, bytes: &[u8]) {
        // SAFETY: as in `read`.
        unsafe {
            self.part(at, bytes.len())
                .copy_from(bytes.as_ptr(), bytes.len())
        };
    }

    fn number(&self, at: u64) -> &AtomicU32 {
        // SAFETY: aligned, in the mapping, and an atomic on the other side too.
        unsafe { &*self.part(at, 4).cast() }
    }
}

impl Drop for Mapped {
    fn drop(&mut self) {
        // SAFETY: the mapping that `take` made; nothing borrowed from it outlives this.
        unsafe { libc::munmap(self.at.cast(), self.size as usize) };
    }
}

pub struct Block {
    memory: Mapped,
    at: u64,
    input: (u64, usize),
    pub coverage: (u64, usize),
    report: (u64, usize),
}

impl Block {
    /// The block at the guest-physical address that the harness told.
    pub fn at(name: &MemoryName, at: u64) -> Result<Self, String> {
        let memory = Mapped::take(name)?;
        if memory.read(at, 8) != b"rewind01" {
            return Err(format!("no harness's block at {at:#x}"));
        }
        let words: Vec<u64> = memory
            .read(at + 8, 48)
            .chunks(8)
            .map(|word| u64::from_le_bytes(word.try_into().expect("8 bytes")))
            .collect();
        Ok(Self {
            input: (words[0], words[1] as usize),
            coverage: (words[2], words[3] as usize),
            report: (words[4], words[5] as usize),
            memory,
            at,
        })
    }

    /// Gives the harness, which waits for it, its next input.
    pub fn give(&self, input: &[u8]) {
        assert!(input.len() <= self.input.1, "the input fits");
        self.memory.write(self.input.0, input);
        let length = self.memory.number(self.at + LENGTH);
        length.store(input.len() as u32, Ordering::Relaxed);
        let turn = self.memory.number(self.at + TURN);
        turn.fetch_add(1, Ordering::Release);
    }

    /// The crash report; there is one after CRASH.
    pub fn report(&self) -> Vec<u8> {
        self.memory.read(self.report.0, self.report.1)
    }
}
