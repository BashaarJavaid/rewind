//! Mark once, then again and again: let the machine run until it writes to
//! the harness port, and rewind it.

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

async fn byte(machine: &mut Standalone) -> Result<u32, String> {
    match tokio::time::timeout(HANG, machine.client.wait(WaitRequest {})).await {
        Ok(Ok(reply)) => Ok(reply.into_inner().byte),
        Ok(Err(status)) => Err(status.message().to_owned()),
        Err(_) => Err(format!("nothing at the port in {HANG:?}: hung")),
    }
}

/// Whether every rewind was exact and the guest went on well.
pub async fn run(files: &Files, cycle: &Cycle) -> bool {
    let mut machine = Standalone::boot(files).await;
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
        if tally.done == rewinds {
            break None;
        }
        let asked = Instant::now();
        let reply = match machine
            .client
            .rewind(RewindRequest {
                hash,
                ..Default::default()
            })
            .await
        {
            Ok(reply) => reply.into_inner(),
            Err(status) => break Some(status.message().to_owned()),
        };
        let wall = asked.elapsed().as_micros() as u64;
        if let Err(why) = tally.count(&mark, &reply, wall, ran) {
            break Some(why);
        }
    };
    let took = began.elapsed();
    if hash {
        tally.print_exact();
    }
    println!("{} rewinds in {took:?}", tally.done);
    let mut whole =
        ended.is_none() && tally.done == rewinds && (!hash || tally.exact == tally.done);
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
