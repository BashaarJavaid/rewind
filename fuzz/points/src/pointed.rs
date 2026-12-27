//! The rewind loop on a machine of the cluster: started from a point, marked through its worker, then rewound by the
//! orders of its own VMM, as ../exec does it on a machine of no cluster.

use std::path::Path;
use std::time::{Duration, Instant};

use fuzz_core::{Executor, Outcome, Verdict};
use tokio::runtime::Runtime;
use tonic::transport::{Channel, Endpoint};
use virtax_host_module::MemoryName;
use virtax_vmm::vmm_client::VmmClient;
use virtax_vmm::{HoldingRequest, Range, RewindRequest, WaitRequest, holding_answer};

use crate::cluster::Here;
use crate::guest::Block;

const READY: u32 = 0x01;
const DONE: u32 = 0x02;
const CRASH: u32 = 0x03;
const BOOTING: Duration = Duration::from_secs(60);
const VMMS: &str = "/run/virtax/vmm";

/// The machine is refused a rewind once it used its disk: nothing is left to write, and what the guest's own programs
/// read is in memory.
const LOAD: &str = "sync; mount -o remount,ro /; cat /bin/busybox /lib/* /etc/* >/dev/null 2>&1; \
    find /bin /sbin /usr/bin /usr/sbin /etc >/dev/null; ls -d /sys/class/net/*/device 2>/dev/null | wc -l; sleep 2";

/// The orders of a machine's VMM, and what its harness says.
pub struct Vmm {
    runtime: Runtime,
    client: VmmClient<Channel>,
}

impl Vmm {
    /// Finds the VMM that holds the machine: this has to run on its worker, as root.
    pub fn of(machine: &Here) -> Result<Self, String> {
        // One thread: the loop waits for one thing at a time, and is woken by it with no other thread between.
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| error.to_string())?;
        let id: &str = machine.id.as_ref();
        let sockets = std::fs::read_dir(VMMS).map_err(|error| format!("{VMMS}: {error}"))?;
        for socket in sockets.filter_map(Result::ok).map(|entry| entry.path()) {
            if socket.extension().is_none_or(|kind| kind != "sock") {
                continue;
            }
            let client = runtime.block_on(async {
                let endpoint =
                    Endpoint::from_shared(format!("unix://{}", socket.display())).ok()?;
                let mut client = VmmClient::new(endpoint.connect().await.ok()?);
                let holding = client.holding(HoldingRequest::default()).await.ok()?;
                let Some(holding_answer::Holding::Busy(busy)) = holding.into_inner().holding else {
                    return None;
                };
                busy.holding
                    .is_some_and(|held| held.id == id)
                    .then_some(client)
            });
            if let Some(client) = client {
                return Ok(Self { runtime, client });
            }
        }
        Err(format!("no VMM here holds {id}"))
    }

    fn said(&mut self, within: Duration) -> Result<Option<u32>, String> {
        let client = &mut self.client;
        let said = async { tokio::time::timeout(within, client.wait(WaitRequest {})).await };
        match self.runtime.block_on(said) {
            Ok(Ok(reply)) => Ok(Some(reply.into_inner().byte)),
            Ok(Err(status)) => Err(format!("the machine: {}", status.message())),
            Err(_) => Ok(None),
        }
    }

    /// Waits until the harness says READY: where its block is, as 8 bytes, comes first.
    pub fn ready(&mut self) -> Result<u64, String> {
        let mut next = || {
            let byte = self.said(BOOTING)?;
            byte.ok_or_else(|| format!("the harness said nothing in {BOOTING:?}"))
        };
        let mut block = 0;
        for place in 0..8 {
            block |= u64::from(next()?) << (8 * place);
        }
        match next()? {
            READY => Ok(block),
            byte => Err(format!("byte {byte:#x} in place of READY")),
        }
    }
}

/// The block of the harness in the memory of `machine`, which has to be dropped before a point is taken.
fn block_of(machine: &Here, at: u64) -> Result<Block, String> {
    let name = MemoryName::try_from(format!("virtax-{}", machine.id))
        .map_err(|error| format!("{error:?}"))?;
    Block::at(&name, at)
}

/// Runs one input that is not taken back.
pub fn once(machine: &Here, at: u64, input: &[u8], budget: Duration) -> Result<(), String> {
    let mut vmm = Vmm::of(machine)?;
    block_of(machine, at)?.give(input);
    match vmm.said(budget)? {
        Some(DONE) => Ok(()),
        other => Err(format!("it did not end as it did before: {other:?}")),
    }
}

pub struct Pointed {
    vmm: Vmm,
    block: Block,
    budget: Duration,
    mark: Vec<u8>,
    every: u64,
    pub ran: u64,
    pub exact: u64,
    pub coverage: Vec<u8>,
    /// Why no further input can be run.
    pub stopped: Option<String>,
    // Last, so that the machine is removed when nothing has its memory mapped.
    machine: Here,
}

// SAFETY: one thread has it at a time, and the block's mapping is the process's, not a thread's.
unsafe impl Send for Pointed {}

impl Pointed {
    /// Marks `machine`, just started from a point whose harness's block is at `at`. Every `every`th rewind is hashed
    /// and compared with the mark.
    pub fn new(machine: Here, at: u64, budget: Duration, every: u64) -> Result<Self, String> {
        let devices = machine.run(LOAD)?;
        if devices != "0" {
            return Err(format!("{} network devices in the guest", devices));
        }
        let mark = machine.mark()?;
        Ok(Self {
            vmm: Vmm::of(&machine)?,
            block: block_of(&machine, at)?,
            budget,
            mark,
            every,
            ran: 0,
            exact: 0,
            coverage: Vec::new(),
            stopped: None,
            machine,
        })
    }

    pub fn id(&self) -> &str {
        self.machine.id.as_ref()
    }

    fn once(&mut self, input: &[u8]) -> Result<Verdict, String> {
        self.block.give(input);
        let verdict = match self.vmm.said(self.budget)? {
            None => Verdict::Hang,
            Some(DONE) => Verdict::Ok,
            Some(CRASH) => {
                let report = self.block.report();
                let key = report.split(|byte| *byte == 0 || *byte == b'\n').next();
                Verdict::Crash {
                    key: String::from_utf8_lossy(key.unwrap_or_default()).into_owned(),
                }
            }
            Some(byte) => return Err(format!("the harness said {byte:#x}")),
        };
        let (at, size) = self.block.coverage;
        let hash = self.every != 0 && self.ran.is_multiple_of(self.every);
        let request = RewindRequest {
            hash,
            coverage: Some(Range {
                at,
                size: size as u64,
            }),
            ..Default::default()
        };
        let reply = self.vmm.runtime.block_on(self.vmm.client.rewind(request));
        let reply = reply.map_err(|status| format!("the rewind failed: {}", status.message()))?;
        let reply = reply.into_inner();
        if !reply.refused.is_empty() {
            return Err(format!("the rewind was refused: {}", reply.refused));
        }
        if hash {
            if reply.state_hash != self.mark {
                return Err("the oracle: the machine is not back at its mark".into());
            }
            self.exact += 1;
        }
        self.coverage = reply.coverage;
        Ok(verdict)
    }

    /// How many rewinds were looked at by the oracle.
    pub fn looked(&self) -> u64 {
        self.ran.checked_div(self.every).unwrap_or(0)
    }

    /// Keeps the input that ended the campaign, or hung.
    pub fn keep(&self, dir: &Path, name: &str, input: &[u8]) {
        let kept = std::fs::write(dir.join(format!("{name}-{:06}", self.ran)), input);
        if let Err(why) = kept {
            eprintln!("an input is not kept: {why}");
        }
    }
}

impl Executor for Pointed {
    fn run(&mut self, input: &[u8]) -> Outcome<'_> {
        let began = Instant::now();
        self.ran += 1;
        let verdict = self.once(input).unwrap_or_else(|why| {
            self.stopped = Some(format!("input {}: {why}", self.ran));
            // The trait has no word for it: the campaign looks at `stopped` before the next input.
            Verdict::Hang
        });
        Outcome {
            coverage: &self.coverage,
            verdict,
            micros: began.elapsed().as_micros() as u64,
        }
    }
}
