//! Tries a fuzz target in a machine of a standalone VMM: READY, a mark, then inputs, each from the mark. Says what became
//! of the seeds, of random inputs, and of inputs that must crash. The fuzz loop itself is `fuzz/exec`.

mod guest;
// The machine that Rewind's host tool runs, as it is.
#[allow(dead_code)]
#[path = "../../../rewind/src/standalone.rs"]
mod standalone;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use clap::Parser;
use guest::{CRASH, DONE, Harness, Ran};
use virtax_host_module::MemoryName;

#[derive(Parser)]
struct Flags {
    #[command(flatten)]
    files: standalone::Files,
    /// Every file in it is an input that must end in DONE.
    #[arg(long)]
    seeds: PathBuf,
    /// How many inputs to run, the seeds over and over.
    #[arg(long, default_value_t = 1000)]
    inputs: usize,
    /// How many random inputs to run.
    #[arg(long, default_value_t = 0)]
    random: u64,
    /// The first number of the random inputs.
    #[arg(long, default_value_t = 1)]
    from: u64,
    /// The longest random input, in bytes.
    #[arg(long, default_value_t = 256)]
    longest: u64,
    /// Keep the random inputs here that took an edge no input before took, and of whose calls none was refused: new seeds.
    #[arg(long)]
    keep: Option<PathBuf>,
    /// How many seconds an input may take before it counts as a hang, which ends the run.
    #[arg(long, default_value_t = 5)]
    patience: u64,
    /// Inputs that must end in CRASH, with one key both times.
    #[arg(long)]
    crash: Vec<PathBuf>,
    /// Write every seed's coverage map here, to compare with another boot's.
    #[arg(long)]
    maps: Option<PathBuf>,
}

fn seeds(from: &Path) -> Vec<(String, Vec<u8>)> {
    let mut seeds: Vec<_> = std::fs::read_dir(from)
        .expect("the seeds' directory")
        .map(|entry| entry.expect("an entry").path())
        .map(|path| {
            (
                path.file_name()
                    .expect("a name")
                    .to_string_lossy()
                    .into_owned(),
                std::fs::read(&path).expect("a seed"),
            )
        })
        .collect();
    seeds.sort();
    seeds
}

/// The same input for the same `number` (splitmix64): 1 to `longest` bytes.
fn random(number: u64, longest: u64) -> Vec<u8> {
    let mut state = number.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let mut next = move || {
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut value = state;
        value = (value ^ value >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        value = (value ^ value >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        value ^ value >> 31
    };
    let length = 1 + next() % longest;
    (0..length).map(|_| (next() >> 32) as u8).collect()
}

fn spread(mut values: Vec<Duration>) -> String {
    values.sort_unstable();
    let at = |part: usize| values[(values.len() * part / 1000).min(values.len() - 1)];
    format!(
        "median {:.0?}, p99 {:.0?}, most {:.0?}",
        at(500),
        at(990),
        at(1000)
    )
}

/// What many inputs came to.
#[derive(Default)]
struct Many {
    done: usize,
    calls: u64,
    accepted: u64,
    pages: Vec<u64>,
    ran: Vec<Duration>,
    rewound: Vec<Duration>,
    crashes: BTreeMap<String, (usize, String)>,
}

impl Many {
    fn count(&mut self, name: &str, ran: Ran) {
        match ran.byte {
            DONE => self.done += 1,
            CRASH => {
                let key = ran.report.lines().next().unwrap_or("").to_owned();
                self.crashes.entry(key).or_insert((0, name.to_owned())).0 += 1;
            }
            byte => println!("{name}: byte {byte:#x}"),
        }
        self.calls += u64::from(ran.calls);
        self.accepted += u64::from(ran.accepted);
        self.pages.push(ran.dirty_pages);
        self.ran.push(ran.ran);
        self.rewound.push(ran.rewound);
    }

    fn tell(mut self, what: &str, edges: usize) {
        if self.ran.is_empty() {
            return;
        }
        println!(
            "{what}: {} of {} DONE, {edges} edges in all",
            self.done,
            self.ran.len()
        );
        if self.calls != 0 {
            println!(
                "{what}: {} of {} calls accepted, {:.1}%",
                self.accepted,
                self.calls,
                self.accepted as f64 * 100.0 / self.calls as f64
            );
        }
        self.pages.sort_unstable();
        println!(
            "{what}: pages dirtied: median {}, most {}",
            self.pages[self.pages.len() / 2],
            self.pages[self.pages.len() - 1]
        );
        println!("{what}: the input's run (nested): {}", spread(self.ran));
        println!("{what}: the rewind (nested): {}", spread(self.rewound));
        for (key, (count, first)) in &self.crashes {
            println!("{what}: CRASH x{count}, first {first}: {key}");
        }
    }
}

async fn all(flags: &Flags, harness: &mut Harness) -> Result<bool, String> {
    let seeds = seeds(&flags.seeds);
    let mut good = true;
    let mut maps = Vec::new();
    let mut edges = vec![false; 0];
    let mut see = |map: &[u8]| {
        edges.resize(map.len(), false);
        edges
            .iter_mut()
            .zip(map)
            .for_each(|(seen, count)| *seen |= *count != 0);
        edges.iter().filter(|seen| **seen).count()
    };

    let mut many = Many::default();
    let mut seen = 0;
    let mut unlike = 0;
    for number in 0..flags.inputs {
        let (name, seed) = &seeds[number % seeds.len()];
        let ran = harness
            .run(seed)
            .await
            .map_err(|why| format!("{name}: {why}"))?;
        seen = see(&ran.map);
        good &= ran.byte == DONE;
        if number < seeds.len() {
            println!(
                "seed {name}: {} edges, {} of {} calls accepted, {} pages, {:.0?}",
                ran.map.iter().filter(|count| **count != 0).count(),
                ran.accepted,
                ran.calls,
                ran.dirty_pages,
                ran.ran
            );
            maps.push(ran.map.clone());
        } else if ran.map != maps[number % seeds.len()] {
            unlike += 1;
        }
        many.count(name, ran);
    }
    many.tell("seeds", seen);
    println!(
        "seeds: the map was not the same as the first time in {unlike} of {}",
        flags.inputs.saturating_sub(seeds.len())
    );
    if let Some(file) = &flags.maps {
        std::fs::write(file, maps.concat()).expect("the maps are written");
    }

    let mut many = Many::default();
    for number in flags.from..flags.from + flags.random {
        let name = format!("random {number}");
        let input = random(number, flags.longest);
        let ran = harness
            .run(&input)
            .await
            .map_err(|why| format!("{name}: {why}"))?;
        let before = std::mem::replace(&mut seen, see(&ran.map));
        if let Some(keep) = &flags.keep
            && seen > before
            && (ran.byte, ran.accepted) == (DONE, ran.calls)
        {
            std::fs::write(keep.join(format!("random-{number}")), &input)
                .expect("the input is kept");
        }
        many.count(&name, ran);
    }
    many.tell("random", seen);

    for file in &flags.crash {
        let input = std::fs::read(file).expect("an input");
        let mut keys = Vec::new();
        for _ in 0..2 {
            let ran = harness.run(&input).await?;
            good &= ran.byte == CRASH;
            println!(
                "{}: byte {}, {}",
                file.display(),
                ran.byte,
                ran.report.lines().next().unwrap_or("no key")
            );
            if keys.is_empty() {
                ran.report
                    .lines()
                    .skip(1)
                    .take(24)
                    .for_each(|line| println!("    {line}"));
            }
            keys.push(ran.report.lines().next().map(str::to_owned));
        }
        good &= keys[0] == keys[1];
    }
    // The machine goes on from the mark as it did at first.
    let ran = harness.run(&seeds[0].1).await?;
    good &= ran.byte == DONE;
    Ok(good)
}

#[tokio::main]
async fn main() {
    let flags = Flags::parse();
    let machine = standalone::Standalone::boot(&flags.files).await;
    // All from memory, and the disk read only before the target starts: a rewind after the disk was used is refused.
    let ready = machine
        .run(
            "loaded",
            "mount -t tmpfs tmpfs /tmp && cp -r /target /tmp && sync && mount -o remount,ro / && echo $(ls -d /sys/class/net/*/device 2>/dev/null | wc -l) network devices",
        )
        .await;
    assert_eq!(
        ready,
        "0 network devices",
        "the guest is made ready:\n{}",
        machine.console()
    );
    println!(
        "guest: {ready}; its kernel is at {}",
        machine.run("text", "grep ' T _text$' /proc/kallsyms").await
    );
    machine
        .run(
            "started",
            "{ /tmp/target/start >/tmp/log 2>&1 & } && echo started",
        )
        .await;
    let began = Instant::now();
    let name = MemoryName::try_from(format!("rewind-{}", std::process::id())).expect("a name");
    let good = match Harness::ready(
        &name,
        machine.client.clone(),
        Duration::from_secs(flags.patience),
    )
    .await
    {
        Ok(mut harness) => {
            println!("READY and marked, {:.1?} after the start", began.elapsed());
            all(&flags, &mut harness).await
        }
        Err(why) => Err(why),
    };
    match &good {
        Ok(true) => println!("PASS"),
        Ok(false) => println!("FAIL"),
        Err(why) => {
            println!("FAIL: {why}");
            let console = machine.console();
            let lines: Vec<_> = console.lines().collect();
            lines[lines.len().saturating_sub(40)..]
                .iter()
                .for_each(|line| println!("| {line}"));
            let harness = "tail -n 5 /tmp/log; for id in $(pidof harness); do grep State /proc/$id/status; cat /proc/$id/stack; done";
            println!(
                "harness: {}",
                machine
                    .run("log", &format!("{{ {harness}; }} | tr '\\n' ';'"))
                    .await
            );
        }
    }
    machine.end().await;
    std::process::exit(i32::from(good != Ok(true)));
}
