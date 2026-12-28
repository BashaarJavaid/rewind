//! The guest's block (guest/amb.rs), mapped here beside the VMM's own mapping of the machine's memory: a memory of the
//! host module may be taken more than once.

use std::os::fd::AsRawFd;
use std::sync::atomic::{AtomicU32, Ordering};

use virtax_host_module::{Memory, MemoryName};

const MAGIC: &[u8; 8] = b"rewindam";
/// Where in the block they are, in words of 4 bytes.
const N: usize = 2;
const ANSWER: usize = 3;
const TURN: usize = 4;
const WORDS: usize = 5;

pub struct Block {
    page: *mut libc::c_void,
    _memory: Memory,
}

impl Drop for Block {
    fn drop(&mut self) {
        // SAFETY: the mapping that `at` made; `words` lends it no longer than this lives. The host module lets the
        // memory go only once nobody maps it.
        unsafe { libc::munmap(self.page, 4096) };
    }
}

impl Block {
    /// The block at the guest-physical address that the guest told: an offset in its memory, below 3 GiB
    /// (worker/vmm/src/vm/arch/x86_64/layout.rs, `ram`).
    pub fn at(name: &MemoryName, at: u64) -> Result<Self, String> {
        let memory = Memory::take(name)
            .map_err(|error| format!("the host module: {error}"))?
            .map_err(|refused| format!("the machine's memory: {refused:?}"))?;
        if !at.is_multiple_of(4096) || at >= memory.size().0.min(3 << 30) {
            return Err(format!("the guest's block cannot be at {at:#x}"));
        }
        // SAFETY: a new mapping of one page, placed by the kernel.
        let page = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                4096,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                memory.file().as_raw_fd(),
                at.cast_signed(),
            )
        };
        if page == libc::MAP_FAILED {
            let error = std::io::Error::last_os_error();
            return Err(format!("the machine's memory: {error}"));
        }
        let block = Self {
            page,
            _memory: memory,
        };
        let magic = [0, 1].map(|word: usize| block.words()[word].load(Ordering::Acquire));
        if magic.map(u32::to_le_bytes).concat() != MAGIC {
            return Err(format!("no guest's block at {at:#x}"));
        }
        Ok(block)
    }

    fn words(&self) -> &[AtomicU32; WORDS] {
        // SAFETY: the page is mapped as long as this lives, has room for them, and they are atomics on the other side.
        unsafe { &*self.page.cast() }
    }

    /// Of how many numbers the guest, which waits for the answer, asks for one.
    pub fn n(&self) -> u32 {
        self.words()[N].load(Ordering::Acquire)
    }

    pub fn answer(&self, answer: u32) {
        self.words()[ANSWER].store(answer, Ordering::Relaxed);
        self.words()[TURN].fetch_add(1, Ordering::Release);
    }
}
