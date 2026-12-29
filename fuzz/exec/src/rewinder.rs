//! The rewind loop: one machine, marked when its harness says READY. Each input is written into its memory, the machine
//! runs until the harness answers or the budget is over, and is then put back to the mark.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use fuzz_core::{Executor, Outcome, Verdict};
use tokio::runtime::Runtime;
use tonic::transport::Channel;
use virtax_host_module::MemoryName;
use virtax_vmm::vmm_client::VmmClient;
use virtax_vmm::{MarkRequest, Range, RewindRequest, WaitRequest};

use crate::guest::Block;
use crate::standalone::{Files, Standalone};
use crate::{Phases, crash};

const READY: u32 = 0x01;
const DONE: u32 = 0x02;
const CRASH: u32 = 0x03;
const BOOTING: Duration = Duration::from_secs(60);
/// How long a rewind may take, and the machine's end: far longer than any that was measured.
const LIMIT: Duration = Duration::from_secs(30);

/// All from memory, and nothing left to write: a rewind is refused once the machine used its disk.
const LOAD: &str = "mount -t tmpfs tmpfs /tmp && cp -r /target /tmp && sync && mount -o remount,ro / && echo $(ls -d /sys/class/net/*/device 2>/dev/null | wc -l) network devices";

/// `input` is the writing of it and `run` the machine's own time with it, to the harness's byte. Then the rewind: its
/// five steps as the VMM times them, and `order` the rest of the order's time: the coverage map and the call itself. Last,
/// how many pages were written, and how many the VMM keeps to copy them back. With `--copy-back` a kept page counts as
/// written only if its bytes had changed.
const PHASES: &[&str] = &[
    "input", "run", "pause", "release", "devices", "cpu", "resume", "order", "pages", "kept",
];

/// The order of the hashes in a state hash (vmm.proto, MarkReply).
const CLASSES: [&str; 5] = ["memory", "cpu", "tsc", "chips", "devices"];

pub struct Rewinder {
    runtime: Runtime,
    machine: Standalone,
    vmm: VmmClient<Channel>,
    block: Block,
    budget: Duration,
    /// The oracle's hash at the mark, and at which rewinds it is taken again: every so many.
    mark: Vec<u8>,
    every: u64,
    ran: u64,
    exact: u64,
    /// The inputs since the machine was last seen to be exactly at its mark: one of them is at fault when it is not.
    since: Vec<Vec<u8>>,
    faults: PathBuf,
    coverage: Vec<u8>,
    pub phases: Phases,
    /// Why no further input can be run.
    pub stopped: Option<String>,
}

async fn said(vmm: &mut VmmClient<Channel>, within: Duration) -> Result<Option<u32>, String> {
    match tokio::time::timeout(within, vmm.wait(WaitRequest {})).await {
        Ok(Ok(reply)) => Ok(Some(reply.into_inner().byte)),
        Ok(Err(status)) => Err(format!("the machine: {}", status.message())),
        Err(_) => Ok(None),
    }
}

/// Waits until the harness says READY: where its block is, as 8 bytes, comes first.
async fn ready(vmm: &mut VmmClient<Channel>) -> Result<u64, String> {
    let mut next = async || {
        let byte = said(vmm, BOOTING).await?;
        byte.ok_or_else(|| format!("the harness said nothing in {BOOTING:?}"))
    };
    let mut block = 0;
    for place in 0..8 {
        block |= u64::from(next().await?) << (8 * place);
    }
    match next().await? {
        READY => Ok(block),
        byte => Err(format!("byte {byte:#x} in place of READY")),
    }
}

fn micros(since: Instant) -> u64 {
    since.elapsed().as_micros() as u64
}

impl Rewinder {
    /// Boots a machine that has the target in /target and marks it at READY. Every `every`th rewind is checked with the
    /// oracle, and the inputs up to one that is not exact are kept in `faults`, as every input that hangs is. An input
    /// that has the harness say nothing for `budget` of the host's time hangs.
    pub fn new(files: &Files, budget: Duration, every: u64, faults: &Path) -> Result<Self, String> {
        // One thread: the loop waits for one thing at a time, and is woken by it with no other thread between.
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| error.to_string())?;
        std::fs::create_dir_all(faults).map_err(|error| error.to_string())?;
        let (machine, ready) = runtime.block_on(async {
            let machine = Standalone::boot(files).await;
            assert_eq!(
                machine.run("loaded", LOAD).await,
                "0 network devices",
                "the target is loaded:\n{}",
                machine.console()
            );
            machine
                .run(
                    "started",
                    "{ /tmp/target/start >/tmp/log 2>&1 & } && echo started",
                )
                .await;
            let mut vmm = machine.client.clone();
            let ready = async {
                let block = ready(&mut vmm).await?;
                let mark = vmm.mark(MarkRequest { hash: every != 0 }).await;
                let mark = mark.map_err(|status| format!("the mark: {}", status.message()))?;
                Ok::<_, String>((block, mark.into_inner().state_hash))
            };
            let ready = ready.await;
            if ready.is_err() {
                machine.print_console();
            }
            (machine, ready)
        });
        let (block, mark) = ready?;
        let name = MemoryName::try_from(format!("rewind-{}", std::process::id()))
            .map_err(|error| format!("{error:?}"))?;
        Ok(Self {
            vmm: machine.client.clone(),
            block: Block::at(&name, block)?,
            machine,
            runtime,
            budget,
            mark,
            every,
            ran: 0,
            exact: 0,
            since: Vec::new(),
            faults: faults.to_owned(),
            coverage: Vec::new(),
            phases: Phases::new(PHASES),
            stopped: None,
        })
    }

    /// Runs one input from the mark and puts the machine back to it; an error leaves it wherever it is.
    fn once(&mut self, input: &[u8], check: bool) -> Result<Verdict, String> {
        let began = Instant::now();
        self.block.give(input);
        let given = micros(began);
        let began = Instant::now();
        let byte = self.runtime.block_on(said(&mut self.vmm, self.budget))?;
        let ran = micros(began);
        let verdict = match byte {
            None => Verdict::Hang,
            Some(DONE) => Verdict::Ok,
            Some(CRASH) => crash(&self.block.report()),
            Some(byte) => return Err(format!("the harness said {byte:#x}")),
        };
        let (at, size) = self.block.coverage;
        let request = RewindRequest {
            hash: check,
            coverage: Some(Range {
                at,
                size: size as u64,
            }),
            copy_back: self.machine.copy_back,
            ..Default::default()
        };
        let began = Instant::now();
        let reply = self
            .runtime
            .block_on(async { tokio::time::timeout(LIMIT, self.vmm.rewind(request)).await })
            .map_err(|_| format!("the rewind failed: no answer in {LIMIT:?}"))?
            .map_err(|status| format!("the rewind failed: {}", status.message()))?
            .into_inner();
        let order = micros(began);
        if !reply.refused.is_empty() {
            return Err(format!("the rewind was refused: {}", reply.refused));
        }
        if check {
            let wrong: Vec<_> = CLASSES
                .iter()
                .zip(self.mark.chunks(32).zip(reply.state_hash.chunks(32)))
                .filter_map(|(class, (mark, now))| (mark != now).then_some(*class))
                .collect();
            if reply.state_hash.len() != self.mark.len() || !wrong.is_empty() {
                return Err(format!(
                    "the oracle: not back at the mark, in: {}",
                    wrong.join(" ")
                ));
            }
            self.exact += 1;
        } else {
            // One that the oracle looked at took as long as the hash took.
            let step = reply.micros.unwrap_or_default();
            let steps = [
                step.pause,
                step.release,
                step.devices,
                step.cpu,
                step.resume,
            ];
            let rest = order.saturating_sub(steps.iter().sum());
            self.phases.add(
                &[
                    &[given, ran][..],
                    &steps,
                    &[rest, reply.dirty_pages, reply.kept_pages],
                ]
                .concat(),
            );
        }
        self.coverage = reply.coverage;
        Ok(verdict)
    }

    /// Keeps the inputs since the machine was last seen at its mark, the last one the one that ended the campaign.
    fn keep(&self) -> std::io::Result<()> {
        for (number, input) in self.since.iter().enumerate() {
            std::fs::write(self.faults.join(format!("stopped-{number:06}")), input)?;
        }
        Ok(())
    }

    /// What the oracle found.
    pub fn oracle(&self) -> String {
        format!(
            "oracle: {}/{} exact, one rewind in {} looked at",
            self.exact,
            self.ran.checked_div(self.every).unwrap_or(0),
            self.every
        )
    }

    /// Ends the machine and gives its memory up, which nothing may have mapped then. One that does not end is killed.
    pub fn end(self) {
        drop(self.block);
        let end = async { tokio::time::timeout(LIMIT, self.machine.end()).await };
        if self.runtime.block_on(end).is_err() {
            println!(
                "no end in {LIMIT:?}: the machine is killed, the host module keeps its memory"
            );
        }
    }
}

impl Executor for Rewinder {
    fn run(&mut self, input: &[u8]) -> Outcome<'_> {
        let began = Instant::now();
        self.ran += 1;
        let check = self.every != 0 && self.ran.is_multiple_of(self.every);
        self.since.push(input.to_vec());
        let verdict = self.once(input, check).unwrap_or_else(|why| {
            let kept = match self.keep() {
                Ok(()) => format!("{} inputs in {}", self.since.len(), self.faults.display()),
                Err(error) => format!("the inputs are not kept: {error}"),
            };
            self.stopped = Some(format!("input {}: {why}; {kept}", self.ran));
            // Whoever runs the campaign looks at `stopped` before the next input.
            Verdict::Failed
        });
        if verdict == Verdict::Hang {
            // The core counts a hang and keeps no input of it.
            let _ = std::fs::write(self.faults.join(format!("hang-{:06}", self.ran)), input);
        }
        if check || self.every == 0 {
            self.since.clear();
        }
        Outcome {
            coverage: &self.coverage,
            verdict,
            micros: micros(began),
        }
    }
}
