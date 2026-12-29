//! The rewind loop through the worker, by the public API alone: a machine of the installed Virtax, which has to be the
//! patched one, is marked once and rewound after each input. The harness, the target and the way of an input there and
//! back are the baseline's (stock.rs), so that a rewind in place of a new machine is all that is different. The worker's
//! rewinds are those that release pages.

use std::path::Path;
use std::time::{Duration, Instant};

use fuzz_core::{Executor, Outcome, Verdict};
use tokio::runtime::Runtime;
use virtax::{Client, Error, MachineId, RemoveDisks};

use crate::Phases;
use crate::stock::{answer, boot, micros, shell};

/// `run` is the baseline's: the tunnel, the input, the machine's time with it, and the map back. `rewind` is the call as
/// its caller sees it, and `held` how long of that the machine stood still.
const PHASES: &[&str] = &["run", "rewind", "held"];

/// A machine that used its disk since the mark is refused, so what runs then is read first and nothing is left to write.
const LOAD: &str = "sync; mount -o remount,ro /; cat /bin/busybox /lib/* /etc/* >/dev/null 2>&1; \
    find /bin /sbin /usr/bin /usr/sbin /etc >/dev/null; sleep 2";

/// How long a rewind may take: far longer than any that was measured.
const LIMIT: Duration = Duration::from_secs(30);

pub struct Worker {
    runtime: Runtime,
    client: Client,
    machine: MachineId,
    budget: Duration,
    /// The hash at the mark, and one rewind in how many is compared with it.
    mark: Vec<u8>,
    every: u64,
    ran: u64,
    exact: u64,
    coverage: Vec<u8>,
    pub phases: Phases,
    /// Why no further input can be run.
    pub stopped: Option<String>,
}

impl Worker {
    /// Boots a machine with `target` in it on a copy of the disk `image`, and marks it once its harness said READY.
    pub fn new(image: &str, target: &Path, budget: Duration, every: u64) -> Result<Self, String> {
        let runtime = Runtime::new().map_err(|error| error.to_string())?;
        let told = |error: Error| error.to_string();
        let (client, machine, mark) = runtime.block_on(async {
            let client = Client::from_env().await.map_err(told)?;
            // Only a machine with this label can be marked (patches/0040).
            let machine = boot(&client, image, target, Some("rewind")).await?;
            shell(&client, &machine, LOAD).await.map_err(told)?;
            let mut tries = 0..20;
            // A mark is refused for a moment after a command ran in the machine.
            let mark = loop {
                match client.machine(&machine).mark().hash().await {
                    Ok(marked) => break marked.state_hash,
                    Err(why) if tries.next().is_none() => return Err(format!("the mark: {why}")),
                    Err(_) => tokio::time::sleep(Duration::from_millis(500)).await,
                }
            };
            Ok::<_, String>((client, machine, mark))
        })?;
        Ok(Self {
            runtime,
            client,
            machine,
            budget,
            mark,
            every,
            ran: 0,
            exact: 0,
            coverage: Vec::new(),
            phases: Phases::new(PHASES),
            stopped: None,
        })
    }

    fn once(&mut self, input: &[u8]) -> Result<Verdict, String> {
        let check = self.every != 0 && self.ran.is_multiple_of(self.every);
        let machine = self.client.machine(&self.machine);
        let began = Instant::now();
        let answer = answer(&self.client, &self.machine, input, self.budget);
        let (verdict, coverage) = self.runtime.block_on(answer)?;
        let ran = micros(began);
        self.coverage = coverage;
        let began = Instant::now();
        let rewind = async {
            match check {
                true => machine.rewind().hash().await,
                false => machine.rewind().await,
            }
        };
        let rewound = self
            .runtime
            .block_on(async { tokio::time::timeout(LIMIT, rewind).await })
            .map_err(|_| format!("the rewind failed: no answer in {LIMIT:?}"))?
            .map_err(|why| format!("the rewind failed: {why}"))?;
        if check {
            if rewound.state_hash != self.mark {
                return Err("the oracle: the machine is not back at its mark".into());
            }
            self.exact += 1;
        } else {
            let held = rewound.held_still.as_micros() as u64;
            self.phases.add(&[ran, micros(began), held]);
        }
        Ok(verdict)
    }

    /// What the oracle found.
    pub fn oracle(&self) -> String {
        let looked = self.ran.checked_div(self.every).unwrap_or(0);
        format!(
            "oracle: {}/{looked} exact, one rewind in {} looked at",
            self.exact, self.every
        )
    }

    /// Removes the machine and its disk.
    pub fn end(self) -> Result<(), String> {
        let machine = self.client.machine(&self.machine);
        let gone = self.runtime.block_on(async {
            machine.stop().force().wait().await?;
            machine.remove().disks(RemoveDisks::All).await
        });
        gone.map(drop).map_err(|error| error.to_string())
    }
}

impl Executor for Worker {
    fn run(&mut self, input: &[u8]) -> Outcome<'_> {
        let began = Instant::now();
        self.ran += 1;
        let verdict = self.once(input).unwrap_or_else(|why| {
            self.stopped = Some(format!("input {}: {why}", self.ran));
            // Whoever runs the campaign looks at `stopped` before the next input.
            Verdict::Failed
        });
        Outcome {
            coverage: &self.coverage,
            verdict,
            micros: micros(began),
        }
    }
}
