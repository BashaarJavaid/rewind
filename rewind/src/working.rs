//! A machine that works: a shell's loop, timers, a program that takes and
//! gives back memory, one that reads a device by instructions KVM does in
//! parts, and streams to the host. It is marked wherever it is,
//! and again and again runs for a random while and is rewound.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use tonic::transport::{Channel, Endpoint, Uri};
use virtax_vmm::vmm_client::VmmClient;
use virtax_vmm::{MarkRequest, RewindRequest};

use crate::cycle::WARNINGS;
use crate::standalone::{Files, Standalone};
use crate::tally::Tally;

#[derive(clap::Args)]
pub struct Working {
    #[arg(long, default_value_t = 1000)]
    rewinds: u64,
    /// The longest the machine runs between two rewinds; one time in fifty
    /// it runs for 3 s.
    #[arg(long, default_value_t = 20_000)]
    most_us: u64,
    /// Leave the oracle out, to time the rewinds.
    #[arg(long)]
    no_hash: bool,
    #[arg(long, default_value_t = 1)]
    pub seed: u64,
    /// How many machines, each marked once, one after another.
    #[arg(long, default_value_t = 1)]
    machines: u64,
}

/// A xorshift generator.
struct Random(u64);

impl Random {
    fn below(&mut self, most: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % most.max(1)
    }
}

/// The shell's loop, which starts a program each time round.
const SHELL: &str = "i=0; while :; do i=$((i+1)); echo $i >/tmp/shell; ls /proc >/dev/null; done";
const PROGRAMS: [&str; 5] = ["shell", "timer", "alloc", "wide", "chat"];

/// A client of the VMM whose private socket is `orders`.
pub async fn attached(orders: PathBuf) -> VmmClient<Channel> {
    let channel = Endpoint::from_static("http://vmm")
        .connect_with_connector(tower::service_fn(move |_: Uri| {
            let orders = orders.clone();
            async move {
                let stream = tokio::net::UnixStream::connect(orders).await?;
                Ok::<_, std::io::Error>(hyper_util::rt::TokioIo::new(stream))
            }
        }))
        .await
        .expect("the vmm answers at its socket");
    VmmClient::new(channel)
}

/// Marks the machine of `client` and rewinds it: what came of it, and why it
/// ended early, if it did.
pub async fn rewinds(
    client: &mut VmmClient<Channel>,
    working: &Working,
    copy_back: bool,
    seed: u64,
) -> (Tally, Option<String>) {
    let mut random = Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let mut tally = Tally::default();
    let hash = !working.no_hash;
    tokio::time::sleep(Duration::from_micros(random.below(200_000))).await;
    let mark = match client.mark(MarkRequest { hash }).await {
        Ok(mark) => mark.into_inner(),
        Err(status) => return (tally, Some(format!("not marked: {}", status.message()))),
    };
    while tally.done < working.rewinds {
        let ran = Instant::now();
        let long = working.rewinds > 50 && tally.done % 50 == 49;
        let us = match long {
            true => 3_000_000,
            false => random.below(working.most_us),
        };
        tokio::time::sleep(Duration::from_micros(us)).await;
        let ran = ran.elapsed().as_micros() as u64;
        let asked = Instant::now();
        let request = RewindRequest {
            hash,
            copy_back,
            ..Default::default()
        };
        let reply = match client.rewind(request).await {
            Ok(reply) => reply.into_inner(),
            Err(status) => return (tally, Some(status.message().to_owned())),
        };
        let wall = asked.elapsed().as_micros() as u64;
        if let Err(why) = tally.count(&mark, &reply, wall, ran) {
            return (tally, Some(why));
        }
    }
    (tally, None)
}

/// Prints what came of the rewinds: whether all were done and exact.
pub fn told(tally: Tally, ended: &Option<String>, working: &Working) -> bool {
    let whole = ended.is_none() && (working.no_hash || tally.exact == tally.done);
    if !working.no_hash {
        tally.print_exact();
    }
    tally.print_times();
    if let Some(why) = ended {
        println!("ENDED: {why}");
    }
    whole
}

/// How often each program went round, as the guest tells it.
async fn counts(machine: &Standalone, name: &str) -> Vec<u64> {
    let programs = PROGRAMS.join(" ");
    // A count that is being written is empty for a moment.
    let line = machine
        .run(name, &format!("for p in {programs}; do v=; for t in $(seq 100); do v=$(cat /tmp/$p); [ -n \"$v\" ] && break; done; echo $v; done | tr '\\n' ' '"))
        .await;
    line.split_whitespace()
        .filter_map(|word| word.parse().ok())
        .collect()
}

pub async fn run(files: &Files, working: &Working) -> bool {
    for machine in 0..working.machines {
        if working.machines > 1 {
            println!("machine {} of {}", machine + 1, working.machines);
        }
        if !one(files, working, working.seed + machine).await {
            return false;
        }
    }
    true
}

async fn one(files: &Files, working: &Working, seed: u64) -> bool {
    let mut machine = Standalone::boot(files).await;
    machine.ready().await;
    begin(&machine).await;
    let before = machine.run("before", WARNINGS).await;
    let (tally, ended) = rewinds(&mut machine.client, working, machine.copy_back, seed).await;
    let mut whole = told(tally, &ended, working);
    if ended.is_none() {
        whole &= well(&machine, &before).await;
    }
    if !whole {
        machine.print_console();
    }
    machine.end().await;
    whole
}

/// Has the machine work.
pub async fn begin(machine: &Standalone) {
    machine
        .run(
            "programs",
            &format!(
                "touch /tmp/errors; sh -c '{SHELL}' >/dev/null 2>&1 & \
                 for p in timer alloc wide chat; do /tmp/rewind-work $p >/dev/null 2>&1 & done; echo on"
            ),
        )
        .await;
    tokio::time::sleep(Duration::from_secs(1)).await;
}

/// Whether what the machine works at goes on, with no error and nothing new in
/// its kernel's log, which had `before`.
pub async fn well(machine: &Standalone, before: &str) -> bool {
    let first = counts(machine, "first").await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    let then = counts(machine, "then").await;
    let after = machine.run("after", WARNINGS).await;
    let errors = machine.run("errors", "cat /tmp/errors | head -5").await;
    let slept = machine
        .run("slept", "a=$(cut -d. -f1 /proc/uptime); sleep 2; b=$(cut -d. -f1 /proc/uptime); echo $((b - a))")
        .await;
    let went = then.len() == PROGRAMS.len()
        && first.len() == then.len()
        && first.iter().zip(&then).all(|(first, then)| first < then);
    println!(
        "afterwards, 2 s apart: {PROGRAMS:?} went from {first:?} to {then:?}; `sleep 2` took {slept} s"
    );
    println!(
        "errors the programs saw: {errors:?}; new warnings: {}",
        after != before
    );
    let well = went && errors.is_empty() && after == before && ["2", "3"].contains(&&*slept);
    println!(
        "{}",
        if well {
            "guest healthy"
        } else {
            "GUEST NOT WELL"
        }
    );
    if after != before {
        println!("before: {before}\nafter: {after}");
    }
    well
}
