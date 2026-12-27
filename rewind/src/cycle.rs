//! Mark once, then again and again: let the machine run until it writes to
//! the harness port, and rewind it.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use virtax_vmm::{MarkRequest, RewindRequest, WaitRequest};

use crate::spread;
use crate::standalone::{Files, Standalone};

/// The order of the hashes in a state hash (`vmm.proto`, MarkReply).
const CLASSES: [&str; 5] = ["memory", "cpu", "tsc", "chips", "devices"];
const HANG: Duration = Duration::from_secs(10);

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

/// The classes whose hashes differ.
fn differing(mark: &[u8], now: &[u8]) -> Vec<&'static str> {
    if mark.len() != 32 * CLASSES.len() || now.len() != mark.len() {
        return vec!["no hash"];
    }
    CLASSES
        .into_iter()
        .zip(mark.chunks(32).zip(now.chunks(32)))
        .filter_map(|(class, (mark, now))| (mark != now).then_some(class))
        .collect()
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
    // A rewind after the disk was used is refused, so nothing is left to write.
    let ready = machine
        .run(
            "tmpfs",
            "mount -t tmpfs tmpfs /tmp && cp /rewind-loop /tmp && sync && mount -o remount,ro / && echo mounted",
        )
        .await;
    assert_eq!(ready, "mounted", "the guest is made ready");
    machine
        .run(
            "loop",
            &format!("/tmp/rewind-loop {pages} {spin_us} >/dev/null 2>/tmp/errors & echo $!"),
        )
        .await;
    let warnings =
        "dmesg | grep -iE 'warn|bug:|oops|stall|lockup|unstable|call trace|hung' | tr '\\n' ';'";
    let before = machine.run("before", warnings).await;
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

    let mut wrong: BTreeMap<String, u64> = BTreeMap::new();
    let mut times: [Vec<u64>; 9] = Default::default();
    let (mut exact, mut done, mut first) = (0, 0, None);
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
        if done == rewinds {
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
        if !reply.refused.is_empty() {
            break Some(format!("refused: {}", reply.refused));
        }
        done += 1;
        if hash {
            match differing(&mark.state_hash, &reply.state_hash) {
                same if same.is_empty() => exact += 1,
                classes => *wrong.entry(classes.join(" ")).or_default() += 1,
            }
        }
        let micros = reply.micros.unwrap_or_default();
        let steps = [
            micros.pause,
            micros.release,
            micros.devices,
            micros.cpu,
            micros.resume,
        ];
        let all = [
            &steps[..],
            &[steps.iter().sum(), wall, ran, reply.dirty_pages],
        ]
        .concat();
        for (times, value) in times.iter_mut().zip(all) {
            times.push(value);
        }
    };
    let took = began.elapsed();
    if hash {
        println!("{exact}/{done} exact");
        for (classes, count) in &wrong {
            println!("MISMATCH in {classes}: {count} of {done}");
        }
    }
    println!("{done} rewinds in {took:?}");
    if !times[0].is_empty() {
        println!("{:>9} {:>8} {:>8} {:>8}", "us", "median", "p99", "max");
        let names = [
            "pause", "release", "devices", "cpu", "resume", "total", "call", "run", "(pages)",
        ];
        for (name, times) in names.into_iter().zip(times) {
            println!("{name:>9} {}", spread(times));
        }
    }
    let mut whole = ended.is_none() && done == rewinds && (!hash || exact == done);
    match ended {
        Some(why) => println!("ENDED: {why}"),
        None => {
            println!(
                "after the last rewind the guest found its counter and every page as at the mark"
            );
            let after = machine.run("after", warnings).await;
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
        let console = machine.console();
        let tail: Vec<_> = console.lines().rev().take(25).collect();
        println!("--- the end of the console");
        tail.iter().rev().for_each(|line| println!("{line}"));
    }
    machine.end().await;
    whole
}
