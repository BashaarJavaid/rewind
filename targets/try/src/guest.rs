//! The harness's side of guest memory, seen from the host: the block it tells of at its port (harness/src/lib.rs).

use std::os::fd::AsRawFd;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use tonic::transport::Channel;
use virtax_host_module::{Memory, MemoryName};
use virtax_vmm::vmm_client::VmmClient;
use virtax_vmm::{MarkRequest, Range, RewindRequest, WaitRequest};

const READY: u32 = 0x01;
pub const DONE: u32 = 0x02;
pub const CRASH: u32 = 0x03;
const BOOTING: Duration = Duration::from_secs(60);

/// The machine's memory, mapped here beside the VMM's own mapping: a memory of the host module may be taken more than
/// once. Guest-physical addresses are offsets in it below 3 GiB (arch/x86_64/layout.rs, `ram`).
struct Guest {
    at: *mut u8,
    size: u64,
    _memory: Memory,
}

impl Guest {
    fn take(name: &MemoryName) -> Self {
        let memory = Memory::take(name)
            .expect("the module answers")
            .expect("the machine's memory");
        let size = memory.size().0;
        // SAFETY: a new mapping, placed by the kernel.
        let at = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                usize::try_from(size).expect("a size fits"),
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                memory.file().as_raw_fd(),
                0,
            )
        };
        assert_ne!(at, libc::MAP_FAILED, "the memory is mapped");
        Self {
            at: at.cast(),
            size,
            _memory: memory,
        }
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

impl Drop for Guest {
    fn drop(&mut self) {
        // SAFETY: the mapping that `take` made; nothing borrowed from it outlives this.
        unsafe { libc::munmap(self.at.cast(), self.size as usize) };
    }
}

/// What became of one input.
pub struct Ran {
    pub byte: u32,
    pub map: Vec<u8>,
    /// After CRASH: the report, its first line the key.
    pub report: String,
    /// Calls made of the target, and those it took, for a target of calls.
    pub calls: u32,
    pub accepted: u32,
    pub dirty_pages: u64,
    /// From the input to its byte, and the rewind after it.
    pub ran: Duration,
    pub rewound: Duration,
}

/// A harness at its mark.
pub struct Harness {
    guest: Guest,
    vmm: VmmClient<Channel>,
    block: u64,
    input: (u64, usize),
    coverage: (u64, usize),
    report: (u64, usize),
    patience: Duration,
}

async fn said(vmm: &mut VmmClient<Channel>, patience: Duration) -> Result<u32, String> {
    match tokio::time::timeout(patience, vmm.wait(WaitRequest {})).await {
        Ok(Ok(reply)) => Ok(reply.into_inner().byte),
        Ok(Err(status)) => Err(status.message().to_owned()),
        Err(_) => Err(format!("nothing at the port in {patience:?}")),
    }
}

impl Harness {
    /// Waits for READY and marks the machine there. An input that says nothing within `patience` hangs.
    pub async fn ready(
        name: &MemoryName,
        mut vmm: VmmClient<Channel>,
        patience: Duration,
    ) -> Result<Self, String> {
        let mut block = 0;
        for place in 0..8 {
            block |= u64::from(said(&mut vmm, BOOTING).await?) << (8 * place);
        }
        match said(&mut vmm, BOOTING).await? {
            READY => {}
            byte => return Err(format!("byte {byte:#x} in place of READY")),
        }
        let guest = Guest::take(name);
        if guest.read(block, 8) != b"rewind01" {
            return Err(format!("no block at {block:#x}"));
        }
        let word = |index: u64| {
            u64::from_le_bytes(
                guest
                    .read(block + 8 * index, 8)
                    .try_into()
                    .expect("8 bytes"),
            )
        };
        let range = |index| (word(index), word(index + 1) as usize);
        let (input, coverage, report) = (range(1), range(3), range(5));
        vmm.mark(MarkRequest { hash: false })
            .await
            .map_err(|status| format!("the mark: {}", status.message()))?;
        Ok(Self {
            guest,
            vmm,
            block,
            input,
            coverage,
            report,
            patience,
        })
    }

    /// Runs one input from the mark and puts the machine back to it.
    pub async fn run(&mut self, input: &[u8]) -> Result<Ran, String> {
        assert!(input.len() <= self.input.1, "the input fits");
        let [length, turn, calls, accepted] =
            [56, 60, 64, 68].map(|at| self.guest.number(self.block + at));
        let began = Instant::now();
        self.guest.write(self.input.0, input);
        length.store(input.len() as u32, Ordering::Relaxed);
        turn.fetch_add(1, Ordering::Release);
        let byte = said(&mut self.vmm, self.patience).await?;
        let ran = began.elapsed();
        let report = match byte {
            CRASH => self.guest.read(self.report.0, self.report.1),
            _ => Vec::new(),
        };
        let report = report.split(|byte| *byte == 0).next().unwrap_or_default();
        let (calls, accepted) = (
            calls.load(Ordering::Relaxed),
            accepted.load(Ordering::Relaxed),
        );
        let began = Instant::now();
        let (at, size) = self.coverage;
        let reply = self
            .vmm
            .rewind(RewindRequest {
                coverage: Some(Range {
                    at,
                    size: size as u64,
                }),
                ..Default::default()
            })
            .await
            .map_err(|status| format!("the rewind: {}", status.message()))?
            .into_inner();
        // A block queue that moved since the mark is one of the reasons (worker/vmm/src/vm/rewind.rs, `moved`).
        if !reply.refused.is_empty() {
            let report = String::from_utf8_lossy(report);
            return Err(format!(
                "the rewind was refused: {}; the byte was {byte:#x}, the report {report:?}",
                reply.refused
            ));
        }
        Ok(Ran {
            byte,
            map: reply.coverage,
            report: String::from_utf8_lossy(report).into_owned(),
            calls,
            accepted,
            dirty_pages: reply.dirty_pages,
            ran,
            rewound: began.elapsed(),
        })
    }
}
