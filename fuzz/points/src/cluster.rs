//! Machines and points of a running Virtax, by its public API. No machine here has a net, so nothing leaves one.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use tokio::runtime::Handle;
use tokio_stream::StreamExt;
use virtax::{
    Arrival, Client, DiskId, Error, Exec, Machine, MachineId, Point, PointId, PointState,
    RemoveDisks, Size, Typed, Written,
};

/// Where everything the target needs is in the guest: a tmpfs, which reverts with the memory.
pub const TARGET: &str = "/tmp/target";
/// The labels of what is made here: `fuzz=machine`, or what a point is for.
pub const LABEL: &str = "fuzz";
/// On every point: where the harness's block is in the guest's memory.
const BLOCK: &str = "block";

const BOOTING: Duration = Duration::from_secs(60);

#[derive(Clone)]
pub struct Cluster {
    client: Client,
    on: Handle,
}

fn told(error: Error) -> String {
    error.to_string()
}

impl Cluster {
    pub fn new(on: &Handle) -> Result<Self, String> {
        Ok(Self {
            client: on.block_on(Client::from_env()).map_err(told)?,
            on: on.clone(),
        })
    }

    /// A new machine from a copy of the disk `image`, that runs `target`'s start once all its files are there.
    pub fn boot(&self, image: &str, target: &[&Path]) -> Result<Here, String> {
        let made = self.on.block_on(async {
            let disk = self.client.disk(image.to_owned()).copy().wait().await;
            let command = format!(
                "until [ -e /tmp/go ]; do sleep 0.1; done; exec {TARGET}/start >{TARGET}/log 2>&1"
            );
            let disk = disk.map_err(told)?.id;
            let machine = self
                .client
                .machines()
                .create_oci(&disk, Size::default())
                .command(["sh", "-c", &command])
                .name("fuzz: source")
                .label(LABEL, "machine")
                // It can be marked, and so can every machine from a point of it (patches/0040).
                .label("rewind", "true")
                .wait()
                .await;
            Ok::<_, String>((disk, machine))
        });
        let here = self.here(made?)?;
        for file in target {
            let name = file.file_name().ok_or("a file has a name")?;
            let bytes = std::fs::read(file).map_err(|error| error.to_string())?;
            here.put(&format!("{TARGET}/{}", name.to_string_lossy()), &bytes)?;
        }
        here.run("sync; touch /tmp/go")?;
        Ok(here)
    }

    /// A machine that carries on from `point`, on a disk of its own.
    pub fn start(&self, point: &PointId, name: &str) -> Result<Here, String> {
        let made = self.on.block_on(async {
            let disk = self.client.point(point).boot_disk().await;
            let disk = disk.map_err(told)?.id;
            let machine = self
                .client
                .machines()
                .create_from_point(point, &disk)
                .name(name)
                .label(LABEL, "machine")
                .wait()
                .await;
            Ok::<_, String>((disk, machine))
        });
        self.here(made?)
    }

    /// Takes the machine that came, and tells what may leave it. One with a net is refused.
    fn here(&self, (disk, machine): (DiskId, Result<Arrival, Error>)) -> Result<Here, String> {
        let machine = match machine {
            Ok(Arrival::Arrived(machine)) => machine,
            Ok(other) => return Err(format!("a machine did not start: {other:?}")),
            Err(why) => {
                // No machine has it, so nobody else removes it.
                let _ = self
                    .on
                    .block_on(async { self.client.disk(&disk).remove().await });
                return Err(told(why));
            }
        };
        let Machine {
            id, name, shape, ..
        } = machine;
        let here = Here {
            id,
            cluster: self.clone(),
        };
        let nets: Vec<_> = shape.nets().collect();
        println!(
            "machine {} \"{name}\": {} nets, egress {}",
            here.id,
            nets.len(),
            if nets.is_empty() { "none" } else { "OPEN" }
        );
        match nets.is_empty() {
            true => Ok(here),
            false => Err(format!("{} has a net", here.id)),
        }
    }

    pub fn point(&self, id: &PointId) -> Result<Point, String> {
        self.on.block_on(self.client.points().get(id)).map_err(told)
    }
}

/// The guest-physical address of the harness's block in a machine from `point`.
pub fn block(point: &Point) -> Result<u64, String> {
    let label = point.labels.get(BLOCK).map(String::as_str);
    let at = label.and_then(|at| u64::from_str_radix(at, 16).ok());
    at.ok_or_else(|| format!("{} is no point of a target", point.id))
}

/// A machine that is there until this is dropped: it is removed then, with its disk.
pub struct Here {
    pub id: MachineId,
    cluster: Cluster,
}

impl Here {
    fn handle(&self) -> virtax::MachineHandle {
        self.cluster.client.machine(&self.id)
    }

    async fn write(&self, path: &str, bytes: Vec<u8>) -> Result<(), String> {
        let bytes = tokio_stream::once(bytes);
        let fs = self.handle().fs();
        let written = fs.write(path.as_bytes(), bytes, Some(0o755), None).await;
        written.map(drop).map_err(told)
    }

    pub fn put(&self, path: &str, bytes: &[u8]) -> Result<(), String> {
        self.cluster.on.block_on(self.write(path, bytes.to_vec()))
    }

    /// Runs `command` in the machine's shell, which is to end well: what it wrote.
    async fn shell(&self, command: &str) -> Result<String, String> {
        let exec = Exec::new(["sh", "-c", &format!("{{ {command}; }} 2>&1 && echo =done")]);
        let typed = tokio_stream::once(Typed::End);
        let run = async {
            let mut written = self.handle().exec(exec, typed).await.map_err(told)?;
            let mut said = Vec::new();
            while let Some(written) = written.next().await {
                if let Written::Output(bytes) = written.map_err(told)? {
                    said.extend(bytes);
                }
            }
            Ok::<_, String>(String::from_utf8_lossy(&said).into_owned())
        };
        let said = tokio::time::timeout(BOOTING, run).await;
        let said = said.map_err(|_| format!("{command}: no end in {BOOTING:?}"))??;
        match said.strip_suffix("=done\n") {
            Some(said) => Ok(said.trim().to_owned()),
            None => Err(format!("{command}: {said}")),
        }
    }

    pub fn run(&self, command: &str) -> Result<String, String> {
        self.cluster.on.block_on(self.shell(command))
    }

    /// Marks the machine through its worker, which has to know (T-21), and hashes it: a mark is refused for a moment
    /// after a command ran in it.
    pub fn mark(&self) -> Result<Vec<u8>, String> {
        self.cluster.on.block_on(async {
            let mut tries = 0..20;
            loop {
                match self.handle().mark().hash().await {
                    Ok(marked) => return Ok(marked.state_hash),
                    Err(why) if tries.next().is_none() => return Err(format!("the mark: {why}")),
                    Err(_) => tokio::time::sleep(Duration::from_millis(500)).await,
                }
            }
        })
    }

    /// A point of the machine, once all of it is kept. `block` is where the harness's is.
    pub fn capture(&self, kind: &str, name: &str, block: u64) -> Result<PointId, String> {
        let labels = BTreeMap::from([(LABEL, kind.to_owned()), (BLOCK, format!("{block:x}"))]);
        self.cluster.on.block_on(async {
            let mut capture = self.handle().capture().name(name);
            for (label, value) in labels {
                capture = capture.label(label, value);
            }
            let point = capture.wait().await.map_err(told)?;
            match point.state {
                PointState::Failed { why } => Err(format!("the point is not kept: {why}")),
                _ => Ok(point.id),
            }
        })
    }
}

impl Drop for Here {
    fn drop(&mut self) {
        let gone = self.cluster.on.block_on(async {
            self.handle().stop().force().wait().await?;
            self.handle().remove().disks(RemoveDisks::All).await?;
            Ok::<_, Error>(())
        });
        if let Err(why) = gone {
            eprintln!("machine {} is left: {why}", self.id);
        }
    }
}
