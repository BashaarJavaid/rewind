//! The dirty-page view: which pages of a machine one request writes, and whose they were. The machine is put back to its
//! mark after each request, and the rewind names the pages (RewindRequest.pages).

mod guest;
mod picture;
// The machine that Rewind's host tool runs, as it is.
#[allow(dead_code)]
#[path = "../../rewind/src/standalone.rs"]
mod standalone;
mod whose;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use clap::{Parser, Subcommand};
use guest::Harness;
use picture::{Picture, Row};
use virtax_host_module::MemoryName;
use whose::{CLASSES, Class, Owners};

#[derive(Parser)]
struct Flags {
    #[command(flatten)]
    files: standalone::Files,
    #[command(subcommand)]
    what: What,
}

#[derive(Subcommand)]
enum What {
    /// What one request wrote; of two, also what the one wrote and the other did not.
    Show {
        /// A request for Valkey, as a person types it: SET greeting hello
        #[arg(long)]
        request: Vec<String>,
        /// A file with an input of the target's own.
        #[arg(long)]
        input: Vec<PathBuf>,
        /// How often each is run, one after the other in turn: what they write is not the same every time.
        #[arg(long, default_value_t = 10)]
        times: usize,
        /// Write the pictures here, as SVG.
        #[arg(long)]
        out: Option<PathBuf>,
        /// Print what the harness told of the owners.
        #[arg(long)]
        owners: bool,
    },
    /// The check (view/check.c): so many pages of one region, and the view has to say so.
    Check,
    /// What the view adds to a rewind, on the check's target.
    Cost {
        #[arg(long, default_value_t = 300)]
        rewinds: usize,
    },
}

/// The target's files are in the guest's /target (view/run). All is from memory: a rewind after the disk was used is
/// refused.
async fn started(
    files: &standalone::Files,
    view: bool,
) -> Result<(standalone::Standalone, Harness, Option<Owners>), String> {
    let machine = standalone::Standalone::boot(files).await;
    let ready = "mount -t tmpfs tmpfs /tmp && cp -r /target /tmp && sync && mount -o remount,ro / && echo $(ls -d /sys/class/net/*/device 2>/dev/null | wc -l) network devices";
    assert_eq!(machine.run("loaded", ready).await, "0 network devices");
    let asked = if view { "HARNESS_PAGES=1" } else { "" };
    let start = format!("{{ {asked} /tmp/target/start >/tmp/log 2>&1 & }} && echo started");
    machine.run("started", &start).await;
    let name = MemoryName::try_from(format!("rewind-{}", std::process::id())).expect("a name");
    match Harness::ready(&name, machine.client.clone()).await {
        Ok((harness, owners)) if owners.is_some() == view => Ok((machine, harness, owners)),
        other => {
            let why = other
                .err()
                .unwrap_or("the harness told of its pages, or not, unlike asked".into());
            let log = machine
                .run("log", "tail -n 5 /tmp/log | tr '\\n' ';'")
                .await;
            machine.end().await;
            Err(format!("{why}; the harness: {log}"))
        }
    }
}

fn colour(class: Class) -> [u8; 3] {
    match class {
        Class::Target => [255, 150, 40],
        Class::Unknown => [240, 240, 240],
        Class::Kernel => [70, 150, 255],
        Class::Cache => [60, 210, 190],
        Class::Other => [200, 110, 255],
        Class::Harness => [120, 130, 90],
    }
}

/// The lines of a table: a class, then its regions, the largest `most` of them, and one line for all others.
fn rows(counts: &BTreeMap<(Class, &str), Vec<u64>>, columns: usize, most: usize) -> Vec<Row> {
    let mut rows = Vec::new();
    for class in CLASSES {
        let mut regions: Vec<_> = counts.iter().filter(|((of, _), _)| *of == class).collect();
        regions.sort_by_key(|(_, counts)| std::cmp::Reverse(counts.iter().sum::<u64>()));
        let sum = |regions: &[(&(Class, &str), &Vec<u64>)]| -> Vec<u64> {
            (0..columns)
                .map(|at| regions.iter().map(|(_, counts)| counts[at]).sum())
                .collect()
        };
        // A class with nothing is told of too.
        rows.push(Row {
            class: true,
            // The map of a comparison shows whose run it was, not whose page.
            colour: (columns == 1).then(|| colour(class)),
            name: class.name().into(),
            counts: sum(&regions),
        });
        let shown = if regions.len() > most {
            most - 1
        } else {
            regions.len()
        };
        for ((_, name), counts) in &regions[..shown] {
            rows.push(Row {
                class: false,
                colour: None,
                name: (*name).into(),
                counts: counts.to_vec(),
            });
        }
        if shown < regions.len() {
            let name = format!("{} more regions", regions.len() - shown);
            rows.push(Row {
                class: false,
                colour: None,
                name,
                counts: sum(&regions[shown..]),
            });
        }
    }
    rows
}

const LIMITS: &str = "Whose a page is was read in the guest just before the mark. Pages that were free then, or that the \
    guest's kernel puts no mark on, are unknown: they are counted as that and as nothing else.";

fn size(pages: u64) -> String {
    format!("{} MiB", pages / 256)
}

fn one(name: &str, pages: &BTreeSet<u64>, total: u64, owners: &Owners, most: usize) -> Picture {
    let counts = owners.count(pages);
    let of = |class| -> u64 {
        counts
            .iter()
            .filter(|((of, _), _)| *of == class)
            .map(|(_, count)| count)
            .sum()
    };
    let share = |class| of(class) as f64 * 100.0 / pages.len().max(1) as f64;
    Picture {
        title: format!("What one request wrote: {name}"),
        about: format!(
            "{} pages of 4 KiB, of the machine's {total} ({}). Target {:.0}% ({} of its {} pages), kernel {:.0}%, unknown {:.0}%.",
            pages.len(),
            size(total),
            share(Class::Target),
            of(Class::Target),
            owners.had(Class::Target),
            share(Class::Kernel),
            share(Class::Unknown),
        ),
        groups: CLASSES.map(colour).into(),
        pages: pages
            .iter()
            .map(|page| {
                (
                    *page,
                    CLASSES
                        .iter()
                        .position(|class| *class == owners.of(*page).0)
                        .expect("a class"),
                )
            })
            .collect(),
        total,
        heads: vec![("pages".into(), None)],
        rows: rows(
            &counts
                .into_iter()
                .map(|(of, count)| (of, vec![count]))
                .collect(),
            1,
            most,
        ),
        notes: vec![LIMITS.into()],
    }
}

/// What a request wrote, every time and ever.
struct Runs {
    every: BTreeSet<u64>,
    ever: BTreeSet<u64>,
}

impl Runs {
    fn of<'a>(mut runs: impl Iterator<Item = &'a BTreeSet<u64>>) -> Self {
        let first = runs.next().expect("it was run");
        let mut of = Self {
            every: first.clone(),
            ever: first.clone(),
        };
        for run in runs {
            of.every.retain(|page| run.contains(page));
            of.ever.extend(run);
        }
        of
    }

    /// The pages it wrote every time and `other` never.
    fn without(&self, other: &Self) -> BTreeSet<u64> {
        self.every.difference(&other.ever).copied().collect()
    }
}

fn two(
    names: [&str; 2],
    runs: [&Runs; 2],
    times: usize,
    total: u64,
    owners: &Owners,
    most: usize,
) -> Picture {
    let [a, b] = runs;
    let sets = [
        a.without(b),
        b.without(a),
        a.every.intersection(&b.every).copied().collect(),
    ];
    let mut counts: BTreeMap<_, Vec<u64>> = BTreeMap::new();
    for (at, set) in sets.iter().enumerate() {
        for (of, count) in owners.count(set) {
            counts.entry(of).or_insert_with(|| vec![0; sets.len()])[at] = count;
        }
    }
    let groups = [
        ("only A", [255, 150, 40]),
        ("only B", [70, 150, 255]),
        ("both", [110, 118, 129]),
    ];
    Picture {
        title: format!("A: {} / B: {}", names[0], names[1]),
        about: format!(
            "Pages written by only A: {}, by only B: {}, by both: {}. Each ran {times} times from the same mark.",
            sets[0].len(),
            sets[1].len(),
            sets[2].len()
        ),
        groups: groups.map(|(_, colour)| colour).into(),
        pages: sets.iter().enumerate().flat_map(|(at, set)| set.iter().map(move |page| (*page, at))).collect(),
        total,
        heads: groups.map(|(name, colour)| (name.into(), Some(colour))).into(),
        rows: rows(&counts, sets.len(), most),
        notes: vec![
            "Only A: written every time A ran and never when B did; only B the other way round; both: every time by each. \
             On the map orange is only A, blue only B, grey both."
                .into(),
            LIMITS.into(),
        ],
    }
}

async fn show(harness: &mut Harness, owners: &Owners, what: &What) -> Result<bool, String> {
    let What::Show {
        request,
        input,
        times,
        out,
        owners: told,
        ..
    } = what
    else {
        unreachable!("asked to show")
    };
    let mut requests = Vec::new();
    for words in request {
        // The Valkey target's plain bytes, to client 0 (targets/valkey/drive.c, rule 9).
        let line = format!("{words}\r\n");
        let length = u8::try_from(line.len()).map_err(|_| "a request is of 253 bytes at most")?;
        requests.push((words.clone(), [&[0xfc, length], line.as_bytes()].concat()));
    }
    for file in input {
        let bytes = std::fs::read(file).map_err(|error| format!("{}: {error}", file.display()))?;
        requests.push((
            format!("input {}", file.file_name().unwrap_or_default().display()),
            bytes,
        ));
    }
    if *told {
        println!("{}", owners.lines);
    }
    let mut runs = vec![Vec::new(); requests.len()];
    // One that is not counted: the first after the mark finds the host's side cold.
    for time in 0..=(*times).max(1) {
        for ((name, input), runs) in requests.iter().zip(&mut runs) {
            let wrote = harness.run(input, true).await?;
            if !wrote.done {
                return Err(format!("{name}: the target crashed"));
            }
            if time != 0 {
                runs.push(wrote.pages);
            }
        }
    }
    let mut pictures = Vec::new();
    for ((name, _), runs) in requests.iter().zip(&runs) {
        let all = Runs::of(runs.iter());
        let counts = runs.iter().map(BTreeSet::len);
        pictures.push([usize::MAX, 6].map(|most| one(name, &runs[0], harness.pages, owners, most)));
        println!("{}", pictures[pictures.len() - 1][0].terminal());
        println!(
            "{name}: run {} times: {} to {} pages, {} of them every time, {} at least once\n",
            runs.len(),
            counts.clone().min().unwrap_or(0),
            counts.max().unwrap_or(0),
            all.every.len(),
            all.ever.len()
        );
        // The control of the comparison: with itself there is nothing to tell.
        if runs.len() > 1 {
            let half = |odd| Runs::of(runs.iter().skip(odd).step_by(2));
            let (even, odd) = (half(0), half(1));
            println!(
                "{name}, its even runs against its odd ones: only the one {}, only the other {}\n",
                even.without(&odd).len(),
                odd.without(&even).len()
            );
        }
    }
    if let ([(a, _), (b, _)], [a_runs, b_runs]) = (&requests[..], &runs[..]) {
        let all = [Runs::of(a_runs.iter()), Runs::of(b_runs.iter())];
        pictures.push([usize::MAX, 4].map(|most| {
            two(
                [a, b],
                [&all[0], &all[1]],
                a_runs.len(),
                harness.pages,
                owners,
                most,
            )
        }));
        println!("{}", pictures[pictures.len() - 1][0].terminal());
    }
    if let Some(out) = out {
        for (picture, name) in pictures.iter().zip(if requests.len() == 2 {
            ["a", "b", "compared"]
        } else {
            ["a", "b", "c"]
        }) {
            let file = out.join(format!("{name}.svg"));
            std::fs::write(&file, picture[1].svg())
                .map_err(|error| format!("{}: {error}", file.display()))?;
            println!("wrote {}", file.display());
        }
    }
    Ok(true)
}

fn ask(region: u8, pages: u32) -> Vec<u8> {
    [&[region][..], &pages.to_le_bytes()].concat()
}

async fn check(harness: &mut Harness, owners: &Owners) -> Result<bool, String> {
    const REGIONS: [(u8, Class, &str, &[u32]); 5] = [
        (b'h', Class::Target, "heap", &[1, 100, 10_000]),
        (b'f', Class::Target, "file view-check", &[1, 100, 10_000]),
        (b'a', Class::Target, "anonymous mapping", &[1, 100, 10_000]),
        (b's', Class::Target, "stack", &[1, 100, 1_000]),
        (b'n', Class::Unknown, "", &[1, 100, 10_000]),
    ];
    let mut good = true;
    println!(
        "{:<34}{:>8}{:>9}{:>9}{:>9}{:>9}{:>9}",
        "", "written", "without", "told", "target", "kernel", "unknown"
    );
    for (letter, class, name, sizes) in REGIONS {
        let mut without = 0;
        let mut target_without = 0;
        for size in [&[0], sizes].concat() {
            // Three times: it has to be so every time.
            for _ in 0..3 {
                let wrote = harness.run(&ask(letter, size), true).await?;
                let counts = owners.count(&wrote.pages);
                let all = |class| -> u64 {
                    counts
                        .iter()
                        .filter(|((of, _), _)| *of == class)
                        .map(|(_, count)| count)
                        .sum()
                };
                // Of memory that is new, all that was not known at the mark counts: any page may have been taken.
                let told = if name.is_empty() {
                    all(class)
                } else {
                    counts.get(&(class, name)).copied().unwrap_or(0)
                };
                if size == 0 {
                    (without, target_without) = (told, all(Class::Target));
                }
                // Memory that is new brings page tables and the like with it, and must not be told as the target's.
                let right = match class {
                    Class::Unknown => {
                        told >= u64::from(size) && all(Class::Target) == target_without
                    }
                    _ => told == without + u64::from(size),
                };
                good &= right && wrote.done;
                println!(
                    "{:<34}{size:>8}{without:>9}{told:>9}{:>9}{:>9}{:>9}  {}",
                    if name.is_empty() {
                        "mapped after the mark: unknown"
                    } else {
                        name
                    },
                    all(Class::Target),
                    all(Class::Kernel),
                    all(Class::Unknown),
                    if right { "ok" } else { "WRONG" }
                );
            }
        }
    }
    Ok(good)
}

fn at(times: &mut [Duration], part: usize) -> u128 {
    times.sort_unstable();
    times[times.len() * part / 100].as_micros()
}

async fn cost(
    harness: &mut Harness,
    owners: Option<&Owners>,
    rewinds: usize,
) -> Result<(), String> {
    for (letter, pages) in [
        (b'h', 100),
        (b'h', 1_000),
        (b'h', 10_000),
        (b'e', 1_000),
        (b'e', 5_000),
    ] {
        let input = ask(letter, pages);
        let mut times = [Vec::new(), Vec::new()];
        let (mut dirty, mut runs, mut whose) = (0, 0, Vec::new());
        let rewinds = if pages > 1_000 { rewinds / 5 } else { rewinds };
        for turn in 0..rewinds {
            // One of each in turn, and each first as often as the other.
            for view in [turn % 2 == 0, turn % 2 != 0] {
                let wrote = harness.run(&input, view).await?;
                times[usize::from(view)].push(wrote.rewound);
                if view {
                    dirty = wrote.dirty;
                    let last = |page: &&u64| !wrote.pages.contains(&(**page + 1));
                    runs = wrote.pages.iter().filter(last).count();
                    if let Some(owners) = owners {
                        let began = Instant::now();
                        owners.count(&wrote.pages);
                        whose.push(began.elapsed());
                    }
                }
            }
        }
        let [off, on] = &mut times;
        let mut more: Vec<_> = off
            .iter()
            .zip(&*on)
            .map(|(off, on)| on.as_micros() as i64 - off.as_micros() as i64)
            .collect();
        more.sort_unstable();
        print!(
            "{dirty:>6} dirty in {runs:>4} runs, {rewinds:>3} each: off {:>5} / {:>5}, on {:>5} / {:>5}, more by {:>3} ({} to {})",
            at(off, 50),
            at(off, 99),
            at(on, 50),
            at(on, 99),
            more[more.len() / 2],
            more[more.len() / 4],
            more[more.len() * 3 / 4],
        );
        match whose.is_empty() {
            true => println!(),
            false => println!("; whose they are {}", at(&mut whose, 50)),
        }
    }
    Ok(())
}

async fn all(flags: &Flags) -> Result<bool, String> {
    // Of the pages a rewind copies back it names those that changed, not all that were written.
    if flags.files.copy_back {
        return Err("--copy-back is not for the view: it shows the pages that were written".into());
    }
    if let What::Cost { rewinds } = flags.what {
        println!(
            "The rewind as its caller sees it, us, nested: median / p99 without the pages asked for, and with; the median \
             of what each was more than the one beside it (and the quarters)."
        );
        for view in [false, true, false, true] {
            println!(
                "The harness {}:",
                if view {
                    "told whose the pages are"
                } else {
                    "was not asked whose"
                }
            );
            let (machine, mut harness, owners) = started(&flags.files, view).await?;
            let good = cost(&mut harness, owners.as_ref(), rewinds).await;
            drop(harness);
            machine.end().await;
            good?;
        }
        return Ok(true);
    }
    let (machine, mut harness, owners) = started(&flags.files, true).await?;
    let owners = owners.expect("they were asked for");
    let good = match &flags.what {
        What::Check => check(&mut harness, &owners).await,
        what => show(&mut harness, &owners, what).await,
    };
    drop(harness);
    machine.end().await;
    good
}

#[tokio::main]
async fn main() {
    let good = all(&Flags::parse()).await;
    match &good {
        Ok(true) => println!("PASS"),
        Ok(false) => println!("FAIL"),
        Err(why) => println!("FAIL: {why}"),
    }
    std::process::exit(i32::from(good != Ok(true)));
}
