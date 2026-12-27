//! The harness of a machine at its mark (harness/src/lib.rs), and what one input wrote.

use std::collections::BTreeSet;
use std::os::fd::AsRawFd;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use tonic::transport::Channel;
use virtax_host_module::{Memory, MemoryName};
use virtax_vmm::vmm_client::VmmClient;
use virtax_vmm::{MarkRequest, RewindRequest, WaitRequest};

use crate::whose::Owners;

const READY: u32 = 0x01;
const DONE: u32 = 0x02;
const PATIENCE: Duration = Duration::from_secs(60);
/// Guest-physical addresses are offsets in the memory below this (worker/vmm/src/vm/arch/x86_64/layout.rs, `ram`).
const LOW_END: u64 = 3 << 30;

/// The machine's memory, mapped beside the VMM's own mapping.
struct Guest {
    at: *mut u8,
    size: u64,
    _memory: Memory,
}

impl Guest {
    fn take(name: &MemoryName) -> Result<Self, String> {
        let memory = Memory::take(name)
            .map_err(|error| error.to_string())?
            .map_err(|error| format!("{error:?}"))?;
        let size = memory.size().0;
        if size > LOW_END {
            return Err("the view is for a machine of 3 GiB at most".into());
        }
        let (read_write, shared) = (libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED);
        let file = memory.file().as_raw_fd();
        // SAFETY: a new mapping, placed by the kernel.
        let at = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                size as usize,
                read_write,
                shared,
                file,
                0,
            )
        };
        if at == libc::MAP_FAILED {
            return Err(std::io::Error::last_os_error().to_string());
        }
        Ok(Self {
            at: at.cast(),
            size,
            _memory: memory,
        })
    }

    fn part(&self, at: u64, size: usize) -> *mut u8 {
        let end = at.checked_add(size as u64);
        assert!(
            end.is_some_and(|end| end <= self.size),
            "{at:#x} is in the memory"
        );
        // SAFETY: inside the mapping.
        unsafe { self.at.add(at as usize) }
    }

    fn read(&self, at: u64, size: usize) -> Vec<u8> {
        let from = self.part(at, size);
        // SAFETY: `part` checked the range, and the harness leaves it alone between two inputs.
        unsafe { std::slice::from_raw_parts(from, size) }.to_vec()
    }

    fn number(&self, at: u64) -> &AtomicU32 {
        // SAFETY: aligned, in the mapping, and an atomic on the other side too.
        unsafe { &*self.part(at, 4).cast() }
    }
}

impl Drop for Guest {
    fn drop(&mut self) {
        // SAFETY: the mapping that `take` made; nothing borrowed from it outlives this.
        unsafe { libc::munmap(self.at.cast(), self.size as usize) };
    }
}

pub struct Harness {
    guest: Guest,
    vmm: VmmClient<Channel>,
    block: u64,
    /// All pages of the machine.
    pub pages: u64,
}

/// What one input wrote, and how long the rewind after it took its caller.
pub struct Wrote {
    pub done: bool,
    pub dirty: u64,
    /// Empty when not asked for.
    pub pages: BTreeSet<u64>,
    pub rewound: Duration,
}

async fn said(vmm: &mut VmmClient<Channel>) -> Result<u32, String> {
    match tokio::time::timeout(PATIENCE, vmm.wait(WaitRequest {})).await {
        Ok(Ok(reply)) => Ok(reply.into_inner().byte),
        Ok(Err(status)) => Err(status.message().to_owned()),
        Err(_) => Err(format!("nothing at the port in {PATIENCE:?}")),
    }
}

impl Harness {
    /// Waits for READY and marks the machine there. The owners are there if the harness was asked for them.
    pub async fn ready(
        name: &MemoryName,
        mut vmm: VmmClient<Channel>,
    ) -> Result<(Self, Option<Owners>), String> {
        let mut block = 0;
        for place in 0..8 {
            block |= u64::from(said(&mut vmm).await?) << (8 * place);
        }
        match said(&mut vmm).await? {
            READY => {}
            byte => return Err(format!("byte {byte:#x} in place of READY")),
        }
        let guest = Guest::take(name)?;
        if guest.read(block, 8) != b"rewind01" {
            return Err(format!("no block at {block:#x}"));
        }
        let word = |at| {
            let bytes = guest.read(block + at, 8);
            u64::from_le_bytes(bytes.try_into().expect("8 bytes"))
        };
        let owners = match word(80) {
            0 => None,
            size => Some(
                Owners::parse(&guest.read(word(72), size as usize))
                    .ok_or("the harness told of its pages in no way the view knows")?,
            ),
        };
        let mark = vmm.mark(MarkRequest { hash: false }).await;
        let pages = mark
            .map_err(|status| format!("the mark: {}", status.message()))?
            .into_inner()
            .pages_total;
        Ok((
            Self {
                guest,
                vmm,
                block,
                pages,
            },
            owners,
        ))
    }

    /// Runs one input from the mark and puts the machine back to it. `pages` asks which pages were written.
    pub async fn run(&mut self, input: &[u8], pages: bool) -> Result<Wrote, String> {
        let input_at = u64::from_le_bytes(
            self.guest
                .read(self.block + 8, 8)
                .try_into()
                .expect("8 bytes"),
        );
        let to = self.guest.part(input_at, input.len());
        // SAFETY: `part` checked the range, and the harness reads it only once `turn` is one more.
        unsafe { to.copy_from(input.as_ptr(), input.len()) };
        self.guest
            .number(self.block + 56)
            .store(input.len() as u32, Ordering::Relaxed);
        self.guest
            .number(self.block + 60)
            .fetch_add(1, Ordering::Release);
        let byte = said(&mut self.vmm).await?;
        let asked = Instant::now();
        let reply = self
            .vmm
            .rewind(RewindRequest {
                pages,
                ..Default::default()
            })
            .await
            .map_err(|status| format!("the rewind: {}", status.message()))?
            .into_inner();
        let rewound = asked.elapsed();
        if !reply.refused.is_empty() {
            return Err(format!("the rewind was refused: {}", reply.refused));
        }
        let written: BTreeSet<_> = reply
            .runs
            .iter()
            .flat_map(|run| run.first..run.first + run.count)
            .collect();
        if pages && written.len() as u64 != reply.dirty_pages {
            return Err(format!(
                "{} pages are named of {}",
                written.len(),
                reply.dirty_pages
            ));
        }
        Ok(Wrote {
            done: byte == DONE,
            dirty: reply.dirty_pages,
            pages: written,
            rewound,
        })
    }
}
