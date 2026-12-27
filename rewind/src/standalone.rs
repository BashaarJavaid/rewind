//! A machine of a VMM started here, over a memory of the host module's made
//! here, with no worker: as `worker/vmm/tests/frozen.rs` does it.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;
use tonic::transport::Channel;
use virtax_host_module::{Control, MemoryLayerName, MemoryName, Region, Under};
use virtax_machine::proto as machine;
use virtax_program::testing::{Running, unix};
use virtax_vmm::vmm_client::VmmClient;
use virtax_vmm::*;

const PATIENCE: Duration = Duration::from_secs(60);

#[derive(clap::Args)]
pub struct Files {
    /// The VMM to run, built with Rewind's patches.
    #[arg(long)]
    vmm: PathBuf,
    #[arg(long)]
    kernel: PathBuf,
    /// The root disk, with the guest's programs at /rewind-loop and
    /// /rewind-work; it is copied.
    #[arg(long)]
    root: PathBuf,
    /// The assets an `oci` machine is shown (a pmem device).
    #[arg(long)]
    assets: Option<PathBuf>,
    /// The firmware a machine that is refused is started by.
    #[arg(long)]
    firmware: Option<PathBuf>,
    #[arg(long, default_value_t = 1024)]
    mib: u64,
    /// More words for the kernel's command line.
    #[arg(long, default_value = "")]
    append: String,
}

/// What is not as usual of a machine, for one that is to be refused.
#[derive(Default)]
pub struct Odd {
    pub cpus: Option<u32>,
    /// MiB it may grow by.
    pub growth: u64,
    /// The tap of a net it starts with.
    pub tap: Option<&'static str>,
    pub firmware: bool,
    pub append: &'static str,
}

pub fn net(name: &str) -> machine::Net {
    machine::Net {
        name: name.into(),
        address: "10.0.0.2".into(),
    }
}

pub struct Standalone {
    pub client: VmmClient<Channel>,
    running: Running,
    control: Control,
    region: Region,
    seen: Arc<Mutex<String>>,
    typing: mpsc::Sender<ConsoleRequest>,
    _directory: tempfile::TempDir,
}

impl Standalone {
    pub async fn boot(files: &Files) -> Self {
        Self::boot_odd(files, &Odd::default()).await
    }

    pub async fn boot_odd(files: &Files, odd: &Odd) -> Self {
        let directory = tempfile::tempdir().expect("a directory");
        let disk = directory.path().join("root.ext4");
        std::fs::copy(&files.root, &disk).expect("the root disk is copied");
        let size = files.mib << 20;
        let most = size + (odd.growth << 20);
        let cpus = odd.cpus.unwrap_or(1);
        let run = std::process::id();

        let control = Control::open().expect("the host module is loaded");
        let own = MemoryLayerName::try_from(format!("rewind-{run}-own")).expect("a name");
        let region = control
            .create(virtax_machine::Bytes(most), &[], &own)
            .expect("the module answers")
            .expect("a region");
        let memory = MemoryName::try_from(format!("rewind-{run}")).expect("a name");
        control
            .map(&region.name, &memory, virtax_machine::Bytes(0))
            .expect("the module answers")
            .expect("it is mapped");

        let orders = directory.path().join("vmm.sock");
        let blocks = directory.path().join("blocks.sock");
        let word = |path: &PathBuf| path.to_str().expect("a path in UTF-8").to_owned();
        let mut running = Running::start(
            &word(&files.vmm),
            &[
                "--orders",
                &word(&orders),
                "--storage",
                &word(&blocks),
                "--assets",
                &word(&directory.path().join("assets")),
            ],
        );
        let mut client = VmmClient::new(unix(&mut running, &orders).await);
        let (typing, typed) = mpsc::channel(16);
        let mut written = client
            .console(ReceiverStream::new(typed))
            .await
            .expect("the console opens")
            .into_inner();
        let seen = Arc::new(Mutex::new(String::new()));
        let filling = seen.clone();
        tokio::spawn(async move {
            while let Ok(Some(characters)) = written.message().await {
                filling
                    .lock()
                    .expect("no panic while it is held")
                    .push_str(&String::from_utf8_lossy(&characters.bytes));
            }
        });
        let machine = machine::Machine {
            id: "rewind".into(),
            cpus,
            memory: size,
            most: Some(machine::Most { cpus, memory: most }),
            blocks: vec![machine::Block {
                name: "root".into(),
                volume: "root".into(),
            }],
            boot: Some(machine::Boot {
                by: match odd.firmware {
                    true => machine::boot::By::Firmware.into(),
                    false => machine::boot::By::Kernel.into(),
                },
                block: "root".into(),
            }),
            nets: odd.tap.map(|_| net("eth0")).into_iter().collect(),
        };
        let kernel = KernelBoot {
            kernel: word(&files.kernel),
            command_line: format!(
                "console=ttyS0 root=/dev/vda rw init=/init panic=-1 {} {}",
                files.append, odd.append
            ),
            initramfs: None,
        };
        let fittings = Fittings {
            boot: Some(match odd.firmware {
                true => fittings::Boot::Firmware(FirmwareBoot {
                    firmware: word(files.firmware.as_ref().expect("a firmware")),
                }),
                false => fittings::Boot::Kernel(kernel),
            }),
            taps: odd
                .tap
                .map(|tap| Tap {
                    net: "eth0".into(),
                    tap: tap.into(),
                    ..Default::default()
                })
                .into_iter()
                .collect(),
            assets: files
                .assets
                .as_ref()
                .filter(|_| !odd.firmware)
                .map(|assets| Assets {
                    from: vec![word(assets)],
                }),
            memory: Some(memory.to_string()),
            files: vec![File {
                block: "root".into(),
                file: word(&disk),
            }],
            ..Default::default()
        };
        let take = TakeRequest {
            machine: Some(machine),
            fittings: Some(fittings),
        };
        client.take(take).await.expect("the vmm takes the machine");
        client
            .start(StartRequest::default())
            .await
            .expect("the machine starts");
        let this = Self {
            client,
            running,
            control,
            region,
            seen,
            typing,
            _directory: directory,
        };
        if !odd.firmware {
            this.wait("virtax-guest: up").await;
        }
        this
    }

    /// Puts the guest's programs on a tmpfs, reads all of the disk's files into
    /// the page cache and has nothing left to write: a rewind is refused once
    /// the disk was used, for a read too.
    pub async fn ready(&self) {
        let ready = self
            .run(
                "tmpfs",
                "mount -t tmpfs tmpfs /tmp && cp /rewind-loop /rewind-work /tmp && { find / -xdev -type f -exec cat {} + >/dev/null; sync; } && mount -o remount,ro / && echo mounted",
            )
            .await;
        assert_eq!(ready, "mounted", "the guest is made ready");
    }

    /// The region the machine's memory is, and the module's control.
    pub fn memory(&self) -> (&Control, &Region) {
        (&self.control, &self.region)
    }

    /// All the machine wrote to its console.
    pub fn console(&self) -> String {
        self.seen.lock().expect("no panic while it is held").clone()
    }

    pub fn print_console(&self) {
        let console = self.console();
        let tail: Vec<_> = console.lines().rev().take(25).collect();
        println!("--- the end of the console");
        tail.iter().rev().for_each(|line| println!("{line}"));
    }

    async fn wait(&self, wanted: &str) -> String {
        self.wait_for(wanted, PATIENCE).await
    }

    /// The rest of the line in which the console says `wanted`.
    pub async fn wait_for(&self, wanted: &str, patience: Duration) -> String {
        let began = Instant::now();
        loop {
            let seen = self.console();
            if let Some((_, after)) = seen.split_once(wanted)
                && let Some((line, _)) = after.split_once('\n')
            {
                return line.trim().to_owned();
            }
            assert!(
                began.elapsed() < patience,
                "the machine never wrote {wanted:?}:\n{seen}"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// Runs `command` in the machine's shell: what it wrote, on one line. The
    /// `name` is said once for each machine.
    pub async fn run(&self, name: &str, command: &str) -> String {
        let bytes = format!("echo rewind-{name}-$((40 + 2)): $({command})\n").into_bytes();
        self.typing
            .send(ConsoleRequest {
                typed: Some(Characters { bytes }),
            })
            .await
            .expect("the console takes what is typed");
        self.wait(&format!("rewind-{name}-42:")).await
    }

    /// Ends the machine and gives its memory and every layer of it up.
    pub async fn end(mut self) {
        let _ = self.client.stop(StopRequest::default()).await;
        drop(self.typing);
        assert!(self.running.stop().await.success(), "the vmm ends well");
        let own = MemoryLayerName::try_from(format!("rewind-{}-last", std::process::id()))
            .expect("a name");
        let last = self
            .control
            .freeze(&self.region.name, &own)
            .expect("the module answers")
            .expect("it is frozen");
        self.control
            .remove(&self.region.name)
            .expect("the module answers")
            .expect("it is removed");
        for under in last.chain.under.iter().rev() {
            let (Under::Provided(layer) | Under::Shared(layer)) = under;
            self.control
                .forget(layer)
                .expect("the module answers")
                .expect("it is forgotten");
        }
    }
}
