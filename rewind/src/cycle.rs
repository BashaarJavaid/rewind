//! Mark once, then again and again: let the machine run until it writes to
//! the harness port, and rewind it.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use virtax_vmm::{MarkRequest, RewindRequest, WaitRequest};

use crate::standalone::{Files, Standalone};
use crate::tally::Tally;

const HANG: Duration = Duration::from_secs(10);
/// What of the kernel's log says that the machine is not well.
pub const WARNINGS: &str =
    "dmesg | grep -iE 'warn|bug:|oops|stall|lockup|unstable|call trace|hung' | tr '\\n' ';'";

#[derive(clap::Args)]
pub struct Cycle {
    /// How many pages the guest dirties each time round.
    #[arg(long, default_value_t = 1000)]
    pages: u64,
    #[arg(long, default_value_t = 1000)]
    rewinds: u64,
    /// Check every rewind with the oracle.
    #[arg(long)]
    hash: bool,
    /// How long the guest waits after each write to the port: with 0 the mark
    /// lands wherever the guest then is.
    #[arg(long, default_value_t = 5000)]
    spin_us: u64,
}

/// Where KVM counts for each machine that runs on the host.
fn counted() -> BTreeSet<PathBuf> {
    let all = std::fs::read_dir("/sys/kernel/debug/kvm").expect("KVM's counters, in debugfs");
    all.map(|entry| entry.expect("an entry").path())
        .filter(|path| path.is_dir())
        .collect()
}

/// How often KVM has flushed the TLB of the processor of the machine that is
/// counted at `counters`.
fn flushes(counters: &Path) -> Result<u64, String> {
    let count = std::fs::read_to_string(counters.join("tlb_flush"));
    let count = count.map_err(|error| format!("{}: {error}", counters.display()))?;
    count
        .trim()
        .parse()
        .map_err(|_| format!("not a number: {count:?}"))
}

async fn byte(machine: &mut Standalone) -> Result<u32, String> {
    match tokio::time::timeout(HANG, machine.client.wait(WaitRequest {})).await {
        Ok(Ok(reply)) => Ok(reply.into_inner().byte),
        Ok(Err(status)) => Err(status.message().to_owned()),
        Err(_) => Err(format!("nothing at the port in {HANG:?}: hung")),
    }
}

/// Whether every rewind was exact and the guest went on well.
pub async fn run(files: &Files, cycle: &Cycle) -> bool {
    let others = counted();
    let mut machine = Standalone::boot(files).await;
    // The name has a PID as the host's own kernel counts them, which is not
    // the one seen from within a container: what is new is this machine's.
    let counters: Vec<_> = counted().difference(&others).cloned().collect();
    let Cycle {
        pages,
        rewinds,
        hash,
        spin_us,
    } = *cycle;
    machine.ready().await;
    machine
        .run(
            "loop",
            &format!("/tmp/rewind-loop {pages} {spin_us} >/dev/null 2>/tmp/errors & echo $!"),
        )
        .await;
    let before = machine.run("before", WARNINGS).await;
    byte(&mut machine).await.expect("the guest's loop begins");
    let began = Instant::now();
    let mark = machine
        .client
        .mark(MarkRequest { hash })
        .await
        .expect("the machine is marked")
        .into_inner();
    println!(
        "marked in {:?}: {} pages, {pages} dirtied a round{}",
        began.elapsed(),
        mark.pages_total,
        if hash { ", hash on" } else { "" }
    );

    let mut tally = Tally::default();
    let mut first = None;
    let mut high: u64 = 0;
    let mut flushed = Err("not counted".to_owned());
    let began = Instant::now();
    let ended = loop {
        let resumed = Instant::now();
        // What the guest found when it ran on from the mark: the same each time.
        match byte(&mut machine).await {
            Err(why) => break Some(why),
            Ok(byte) if byte & 0x80 == 0 => {
                break Some(format!("the guest found its memory torn: byte {byte:#x}"));
            }
            Ok(byte) if *first.get_or_insert(byte) != byte => {
                break Some(format!(
                    "the guest was at {byte:#x} where it was at {:#x} after the mark",
                    first.unwrap_or(0)
                ));
            }
            Ok(_) => {}
        }
        let ran = resumed.elapsed().as_micros() as u64;
        if machine.copy_back && tally.done == rewinds / 2 {
            flushed = match &counters[..] {
                [counters] => flushes(counters),
                more => Err(format!("{} machines began with this one", more.len())),
            };
        }
        if tally.done == rewinds {
            break None;
        }
        let asked = Instant::now();
        let reply = match machine
            .client
            .rewind(RewindRequest {
                hash,
                copy_back: machine.copy_back,
                pages: tally.done + 1 == rewinds,
                ..Default::default()
            })
            .await
        {
            Ok(reply) => reply.into_inner(),
            Err(status) => break Some(status.message().to_owned()),
        };
        let wall = asked.elapsed().as_micros() as u64;
        // The machine's memory is in two parts when it has more than 3 GiB.
        let above = reply.runs.iter().filter(|run| run.first >= 1 << 20);
        high = above.map(|run| run.count).sum();
        if let Err(why) = tally.count(&mark, &reply, wall, ran) {
            break Some(why);
        }
    };
    let took = began.elapsed();
    if hash {
        tally.print_exact();
    }
    println!("{} rewinds in {took:?}", tally.done);
    if high > 0 {
        println!("of the pages the last one put back, {high} are above 4 GiB");
    }
    let mut whole =
        ended.is_none() && tally.done == rewinds && (!hash || tally.exact == tally.done);
    // The pages that the loop writes each time round are kept by the fifth.
    whole &= !machine.copy_back || rewinds < 5 || tally.kept >= pages.min(1000);
    if machine.copy_back && ended.is_none() {
        // Page tables are copied back too, and what the processor remembers of
        // them has to go each time. The hashes do not tell, nor does the guest
        // where KVM itself runs in a machine and flushes at every exit.
        let half = rewinds - rewinds / 2;
        let since = flushed.and_then(|before| {
            let now = flushes(&counters[0])?;
            now.checked_sub(before)
                .ok_or_else(|| format!("the count fell from {before} to {now}"))
        });
        match since {
            Ok(flushed) if flushed >= half => {
                println!("flushed {flushed} times in the last {half} rewinds");
            }
            Ok(flushed) => {
                println!("MISMATCH in tlb: flushed {flushed} times in the last {half} rewinds");
                whole = false;
            }
            Err(why) => {
                println!("NOT TOLD whether the TLB was flushed: {why}");
                whole = false;
            }
        }
    }
    tally.print_times();
    match ended {
        Some(why) => println!("ENDED: {why}"),
        None => {
            println!(
                "after the last rewind the guest found its counter and every page as at the mark"
            );
            let after = machine.run("after", WARNINGS).await;
            let slept = machine.run("slept", "a=$(cut -d. -f1 /proc/uptime); sleep 2; b=$(cut -d. -f1 /proc/uptime); echo $((b - a)) s of sleep, loop alive: $(pidof rewind-loop | wc -w), errors: $(wc -c </tmp/errors)").await;
            match after == before {
                true => println!("guest: no new warning in its log, {slept}"),
                false => {
                    println!("guest: NEW WARNINGS: {after}, before the mark: {before}; {slept}")
                }
            }
            whole &= after == before;
        }
    }
    if !whole {
        machine.print_console();
    }
    machine.end().await;
    whole
}
