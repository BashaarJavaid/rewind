//! The baseline: the same harness and target on the installed Virtax, through its public API alone. A point is taken of
//! a machine whose harness said READY, and each input gets a new machine from the point, removed afterwards.
//!
//! What speaks for the baseline: machines are started ahead and several at a time; their disks are copied, and what is
//! left of them removed, beside the inputs; the point and its disk are pinned on the worker, so nothing is read from
//! the pool; an input travels over one tunnel to a harness that sleeps until it comes (`stock-harness.patch`), so no
//! process is started for it and no machine that waits takes a processor.

use std::collections::BTreeMap;
use std::path::Path;
use std::pin::pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex as Lock};
use std::time::{Duration, Instant};

use fuzz_core::{Executor, Outcome, Verdict};
use tokio::runtime::Runtime;
use tokio::sync::{Mutex, OwnedSemaphorePermit, Semaphore, mpsc, watch};
use tokio_stream::StreamExt;
use virtax::{
    Arrival, Client, DiskId, Error, Exec, MachineId, PointId, RemoveDisks, Size, TunnelTo, Typed,
    Written,
};

use crate::{MAP, Phases, REPORT, crash};

const DONE: u8 = 0x02;
const CRASH: u8 = 0x03;
/// Where `stock-harness.patch` listens once the target is READY.
const SOCKET: &str = "/tmp/harness.sock";
const BOOTING: Duration = Duration::from_secs(60);

/// `disk` and `start` are made ahead of the input and `stop` and `remove` come after it; `run` is all an input waits
/// for: the tunnel, the input, the machine's time with it, and the map back.
const PHASES: &[&str] = &["disk", "start", "run", "stop", "remove"];

/// A machine from the point that waits for its input.
struct Waiting {
    id: MachineId,
    disk: u64,
    start: u64,
    _alive: OwnedSemaphorePermit,
}

struct Ran {
    number: usize,
    verdict: Verdict,
    coverage: Vec<u8>,
}

struct Shared {
    client: Client,
    source: MachineId,
    point: PointId,
    /// The point's own boot disk, which every machine gets a copy of.
    boot: DiskId,
    inputs: Vec<Vec<u8>>,
    next: AtomicUsize,
    budget: Duration,
    done: AtomicUsize,
    failures: AtomicUsize,
    phases: Lock<Phases>,
}

pub struct Stock {
    runtime: Runtime,
    shared: Arc<Shared>,
    /// Dropped to have every task end.
    go: watch::Sender<bool>,
    /// Closed once every task has ended, those that remove a machine among them.
    results: mpsc::Receiver<Ran>,
    /// Those that came before their turn.
    early: BTreeMap<usize, Ran>,
    next: usize,
    coverage: Vec<u8>,
}

pub(crate) fn micros(since: Instant) -> u64 {
    since.elapsed().as_micros() as u64
}

/// Runs `command` in the machine's shell and says how it ended, and what it wrote.
pub(crate) async fn shell(
    client: &Client,
    machine: &MachineId,
    command: &str,
) -> Result<String, Error> {
    let typed = tokio_stream::once(Typed::End);
    let exec = Exec::new(["sh", "-c", command]);
    let mut written = client.machine(machine).exec(exec, typed).await?;
    let mut said = String::new();
    while let Some(written) = written.next().await {
        match written? {
            Written::Output(bytes) | Written::Errors(bytes) => {
                said.push_str(&String::from_utf8_lossy(&bytes));
            }
            Written::Exited(ended) => said.push_str(&format!("{ended:?}")),
            _ => {}
        }
    }
    Ok(said)
}

/// A machine whose harness said READY, on a disk copied from `image`. With `label`, it has that one, set to `true`.
pub(crate) async fn boot(
    client: &Client,
    image: &str,
    target: &Path,
    label: Option<&str>,
) -> Result<MachineId, String> {
    let told = |error: Error| error.to_string();
    let disk = client.disk(image.to_owned()).copy().wait().await;
    let disk = disk.map_err(told)?;
    let command = "until [ -e /tmp/go ]; do sleep 0.1; done; exec /tmp/target/start";
    let mut source = client
        .machines()
        .create_oci(&disk.id, Size::default())
        .command(["sh", "-c", command])
        .name("fuzz baseline, source");
    if let Some(label) = label {
        source = source.label(label, "true");
    }
    let source = source.wait().await.map_err(told)?;
    let Arrival::Arrived(source) = source else {
        return Err(format!("the first machine did not start: {source:?}"));
    };
    let files = std::fs::read_dir(target).map_err(|error| error.to_string())?;
    for file in files.map(|file| file.expect("an entry").path()) {
        if file.is_file() {
            let name = file.file_name().expect("a name").to_string_lossy();
            let bytes = std::fs::read(&file).map_err(|error| error.to_string())?;
            let path = format!("/tmp/target/{name}").into_bytes();
            let bytes = tokio_stream::once(bytes);
            let fs = client.machine(&source.id).fs();
            let written = fs.write(path, bytes, Some(0o755), None).await;
            written.map_err(told)?;
        }
    }
    // The disk is written out before the point is taken, as for the rewind.
    let wait = format!("touch /tmp/go; sync; until [ -S {SOCKET} ]; do sleep 0.1; done");
    let ready = shell(client, &source.id, &wait);
    let ready = tokio::time::timeout(BOOTING, ready).await;
    ready
        .map_err(|_| "the harness did not say READY")?
        .map_err(told)?;
    Ok(source.id)
}

/// Sends the input through a tunnel and reads what came of it: the harness's byte, the map and the report.
pub(crate) async fn answer(
    client: &Client,
    machine: &MachineId,
    input: &[u8],
    budget: Duration,
) -> Result<(Verdict, Vec<u8>), String> {
    let sent = [&(input.len() as u32).to_le_bytes()[..], input].concat();
    let to = TunnelTo::Socket(SOCKET.to_owned());
    let answer = async {
        let machine = client.machine(machine);
        let mut back = machine
            .tunnel(to, tokio_stream::once(sent))
            .await
            .map_err(|error| error.to_string())?;
        let mut answer = Vec::new();
        while answer.len() < 1 + MAP + REPORT {
            let bytes = back.next().await.ok_or("the tunnel ended")?;
            answer.extend(bytes.map_err(|error| error.to_string())?);
        }
        Ok::<_, String>(answer)
    };
    let Ok(answer) = tokio::time::timeout(budget, answer).await else {
        eprintln!("baseline: no answer to an input in {budget:?}");
        return Ok((Verdict::Hang, vec![0; MAP]));
    };
    let answer = answer?;
    let (map, report) = answer[1..].split_at(MAP);
    match answer[0] {
        DONE => Ok((Verdict::Ok, map.to_vec())),
        CRASH => Ok((crash(report), map.to_vec())),
        byte => Err(format!("the harness said {byte:#x}")),
    }
}

impl Shared {
    /// A machine whose harness said READY, on a disk copied from `image`, and a point of it.
    async fn new(
        image: &str,
        target: &Path,
        inputs: Vec<Vec<u8>>,
        budget: Duration,
    ) -> Result<Self, String> {
        let told = |error: Error| error.to_string();
        let client = Client::from_env().await.map_err(told)?;
        let source = boot(&client, image, target, None).await?;
        let point = client.machine(&source).capture().wait().await;
        let point = point.map_err(told)?;
        client.point(&point.id).pin().await.map_err(told)?;
        let boot = point.disk("boot").ok_or("the point has no boot disk")?;
        Ok(Self {
            boot: boot.to_owned().into(),
            point: point.id.clone(),
            source,
            client,
            inputs,
            next: AtomicUsize::new(0),
            budget,
            done: AtomicUsize::new(0),
            failures: AtomicUsize::new(0),
            phases: Lock::new(Phases::new(PHASES)),
        })
    }

    async fn start(&self, alive: OwnedSemaphorePermit) -> Result<Waiting, String> {
        let began = Instant::now();
        let disk = self.client.disk(&self.boot).copy().wait().await;
        let disk = disk.map_err(|error| error.to_string())?;
        let copied = micros(began);
        let began = Instant::now();
        let machine = self
            .client
            .machines()
            .create_from_point(&self.point, &disk.id)
            .name("fuzz baseline")
            .wait()
            .await;
        match machine {
            Ok(Arrival::Arrived(machine)) => Ok(Waiting {
                id: machine.id,
                disk: copied,
                start: micros(began),
                _alive: alive,
            }),
            Ok(other) => Err(format!("a machine did not start: {other:?}")),
            Err(why) => {
                // The worker has no room, say: a machine that is on its way out makes some.
                let _ = self.client.disk(&disk.id).remove().await;
                tokio::time::sleep(Duration::from_millis(100)).await;
                Err(why.to_string())
            }
        }
    }

    async fn stop(&self, machine: &MachineId) -> Result<(), Error> {
        self.client.machine(machine).stop().force().wait().await?;
        Ok(())
    }

    async fn remove(&self, machine: &MachineId) -> Result<(), Error> {
        let machine = self.client.machine(machine);
        machine.remove().disks(RemoveDisks::All).await?;
        Ok(())
    }

    fn failed(&self, what: &str) {
        self.failures.fetch_add(1, Ordering::Relaxed);
        eprintln!("baseline: {what}");
    }
}

/// Starts machines ahead, one after the other, as long as there is room for one more.
async fn starts(
    shared: Arc<Shared>,
    alive: Arc<Semaphore>,
    pool: mpsc::Sender<Waiting>,
    mut go: watch::Receiver<bool>,
) {
    let over = async { while go.changed().await.is_ok() {} };
    let mut over = pin!(over);
    loop {
        let permit = tokio::select! {
            permit = alive.clone().acquire_owned() => permit.expect("it is never closed"),
            () = &mut over => return,
        };
        match shared.start(permit).await {
            Ok(machine) => {
                if let Err(unsent) = pool.send(machine).await {
                    let _ = shared.stop(&unsent.0.id).await;
                    let _ = shared.remove(&unsent.0.id).await;
                    return;
                }
            }
            Err(why) => shared.failed(&why),
        }
    }
}

/// Runs one input after the other, each on a machine of the pool, once told to go; removes a machine beside the next.
async fn runs(
    shared: Arc<Shared>,
    pool: Arc<Mutex<mpsc::Receiver<Waiting>>>,
    results: mpsc::Sender<Ran>,
    mut go: watch::Receiver<bool>,
) {
    let _ = go.wait_for(|go| *go).await;
    loop {
        let machine = pool.lock().await.recv().await;
        let Some(machine) = machine else { return };
        let number = shared.next.fetch_add(1, Ordering::Relaxed);
        let over = go.has_changed().is_err();
        let Some(input) = shared.inputs.get(number).filter(|_| !over) else {
            let _ = shared.stop(&machine.id).await;
            let _ = shared.remove(&machine.id).await;
            continue;
        };
        let began = Instant::now();
        // An input is tried on one machine alone; the next in line would wait for one that is lost.
        let ran = answer(&shared.client, &machine.id, input, shared.budget).await;
        let ran_for = micros(began);
        let (verdict, coverage) = ran.unwrap_or_else(|why| {
            shared.failed(&format!("input {number}: {why}"));
            (Verdict::Hang, vec![0; MAP])
        });
        shared.done.fetch_add(1, Ordering::Relaxed);
        let ran = Ran {
            number,
            verdict,
            coverage,
        };
        if results.send(ran).await.is_err() {
            return;
        }
        let (shared, results) = (shared.clone(), results.clone());
        tokio::spawn(async move {
            let _until_removed = (results, machine._alive);
            let began = Instant::now();
            if let Err(why) = shared.stop(&machine.id).await {
                shared.failed(&format!("a stop: {why}"));
            }
            let stopped = micros(began);
            let began = Instant::now();
            if let Err(why) = shared.remove(&machine.id).await {
                shared.failed(&format!("a removal: {why}"));
            }
            let mut phases = shared.phases.lock().expect("no panic while it is held");
            phases.add(&[machine.disk, machine.start, ran_for, stopped, micros(began)]);
        });
    }
}

impl Stock {
    /// Takes a point of a machine with `target` in it, whose boot disk is a copy of the disk `image`, and starts
    /// machines from it, `parallel` at a time, until `machines` wait. It runs `inputs` alone, in this order, up to
    /// `parallel` at a time. At most `machines` machines start, wait, run an input or are being removed.
    pub fn new(
        image: &str,
        target: &Path,
        inputs: Vec<Vec<u8>>,
        budget: Duration,
        parallel: usize,
        machines: usize,
    ) -> Result<Self, String> {
        if parallel == 0 || machines == 0 {
            return Err("the baseline needs one machine at least, and one at a time".into());
        }
        let runtime = tokio::runtime::Runtime::new().map_err(|error| error.to_string())?;
        let shared = Arc::new(runtime.block_on(Shared::new(image, target, inputs, budget))?);
        let (go, went) = watch::channel(false);
        let (pool, waiting) = mpsc::channel(machines);
        let (told, results) = mpsc::channel(machines);
        let alive = Arc::new(Semaphore::new(machines));
        let waiting = Arc::new(Mutex::new(waiting));
        for _ in 0..parallel {
            runtime.spawn(starts(
                shared.clone(),
                alive.clone(),
                pool.clone(),
                went.clone(),
            ));
            runtime.spawn(runs(
                shared.clone(),
                waiting.clone(),
                told.clone(),
                went.clone(),
            ));
        }
        // Full before the clock starts: these are the baseline's for nothing.
        let full = runtime.block_on(async {
            while pool.capacity() > 0 && shared.failures.load(Ordering::Relaxed) == 0 {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            pool.capacity() == 0
        });
        drop(pool);
        // `end` waits until no one holds it.
        drop(told);
        let stock = Self {
            runtime,
            shared,
            go,
            results,
            early: BTreeMap::new(),
            next: 0,
            coverage: Vec::new(),
        };
        if !full {
            stock.end()?;
            return Err(format!("there is no room for {machines} machines"));
        }
        Ok(stock)
    }

    /// Where the time went.
    pub fn phases(&self) -> std::sync::MutexGuard<'_, Phases> {
        let phases = self.shared.phases.lock();
        phases.expect("no panic while it is held")
    }

    /// Inputs that were run, those that came before their turn among them: more than the campaign counted.
    pub fn done(&self) -> usize {
        self.shared.done.load(Ordering::Relaxed)
    }

    /// Machines that could not be started, reached or removed.
    pub fn failures(&self) -> usize {
        self.shared.failures.load(Ordering::Relaxed)
    }

    /// Removes every machine, the point and the disks.
    pub fn end(self) -> Result<(), String> {
        let Self {
            runtime,
            shared,
            go,
            mut results,
            ..
        } = self;
        drop(go);
        runtime
            .block_on(async {
                while results.recv().await.is_some() {}
                shared.stop(&shared.source).await?;
                shared.remove(&shared.source).await?;
                shared.client.point(&shared.point).remove().await?;
                Ok::<_, Error>(())
            })
            .map_err(|error| error.to_string())
    }
}

impl Executor for Stock {
    /// What became of the next of the inputs it was made with, which `input` must be.
    fn run(&mut self, input: &[u8]) -> Outcome<'_> {
        let _ = self.go.send(true);
        assert_eq!(
            input, self.shared.inputs[self.next],
            "the inputs are the ones that were told ahead"
        );
        let began = Instant::now();
        while !self.early.contains_key(&self.next) {
            let ran = self.runtime.block_on(self.results.recv());
            let ran = ran.expect("a machine runs the input");
            self.early.insert(ran.number, ran);
        }
        let ran = self.early.remove(&self.next).expect("it is there");
        self.next += 1;
        self.coverage = ran.coverage;
        Outcome {
            coverage: &self.coverage,
            verdict: ran.verdict,
            micros: micros(began),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_baseline_of_no_machines_is_refused_before_anything_is_made() {
        for (parallel, machines) in [(0, 1), (1, 0)] {
            let stock = Stock::new("", Path::new(""), vec![], BOOTING, parallel, machines);
            assert!(stock.err().unwrap().contains("one machine at least"));
        }
    }
}
