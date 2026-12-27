//! Inside a machine that a crash was saved with: attaches to the target, which waits for its next input, gives it the
//! saved one, and stops it where it crashes. Needs root, and nothing of the host: any Virtax can start the machine.
//!   tracer go DIRECTORY   with `input` in DIRECTORY, and `key`, what the campaign called the crash
//!   tracer clear          empties the target's coverage map, for a point that a campaign begins at
//! At the crash it takes commands from its input: bt, regs, x ADDRESS [BYTES], c to let the target end, q.

mod names;
mod target;

use std::io::{BufRead, Write};
use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use target::{Stop, Target};

type Failure = Box<dyn std::error::Error>;

/// How long an input may take to its crash. AddressSanitizer's report alone takes 0.6 s in Valkey.
const PATIENCE: Duration = Duration::from_secs(30);
/// What the target says of itself, a sanitizer's report among it.
const LOG: &str = "/tmp/target/log";

fn main() -> ExitCode {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let done = match words[..] {
        ["go", directory] => go(Path::new(directory)),
        ["clear"] => Target::find().and_then(|target| target.clear().map(|()| true)),
        _ => Err("usage: tracer go DIRECTORY | clear".into()),
    };
    match done {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(why) => {
            eprintln!("tracer: {why}");
            ExitCode::FAILURE
        }
    }
}

/// Whether the crash was the one that was saved.
fn go(directory: &Path) -> Result<bool, Failure> {
    let input = std::fs::read(directory.join("input"))?;
    let key = std::fs::read_to_string(directory.join("key"))?;
    let mut target = Target::find()?;
    target.attach()?;
    println!(
        "attached to process {}, which waits for its input in {}",
        target.process,
        target.frames()?.first().map_or("?", String::as_str)
    );
    println!(
        "the input, {} bytes: {}",
        input.len(),
        input.escape_ascii().to_string().replace("\\n", "\\n\n  ")
    );
    target.give(&input)?;
    let Some(stop) = target.run(Some(PATIENCE))? else {
        println!("no crash in {PATIENCE:?}");
        return Ok(false);
    };
    println!("\nstopped at the crash: {}", stop.name());
    target.found = report();
    print_all(&target.frames()?);
    println!("saved as: {key}");
    if !commands(&mut target)? {
        return Ok(false);
    }
    // Then the harness tells of the crash as it did the campaign, in the same words.
    target.end(stop)?;
    let since = Instant::now();
    while target.report()?.is_empty() && since.elapsed() < PATIENCE {
        std::thread::sleep(Duration::from_millis(20));
    }
    let said = target.report()?;
    let now = said.lines().next().unwrap_or_default();
    println!("the harness says: {now}");
    let same = now == key;
    println!(
        "{}",
        if same {
            "the same crash"
        } else {
            "NOT the crash that was saved"
        }
    );
    Ok(same)
}

fn print_all(lines: &[String]) {
    for (number, line) in lines.iter().enumerate() {
        println!("  #{number} {line}");
    }
}

/// The head of a sanitizer's report, when there is one: "ERROR: AddressSanitizer: KIND on address A at pc P bp B sp S".
/// It ends the process only then, so what led to the fault is seen from there, B, and not from where the target is held.
fn report() -> Option<u64> {
    let log = std::fs::read(LOG).unwrap_or_default();
    let log = String::from_utf8_lossy(&log);
    let report = &log[log.rfind("ERROR: AddressSanitizer")?..];
    report.lines().take(2).for_each(|line| println!("{line}"));
    let mut words = report.lines().next()?.split_whitespace();
    words.find(|word| *word == "bp")?;
    u64::from_str_radix(words.next()?.strip_prefix("0x")?, 16).ok()
}

/// Whether the target is to go on, and not to be left.
fn commands(target: &mut Target) -> Result<bool, Failure> {
    println!("the target is held here: bt, regs, x ADDRESS [BYTES], c to let it end, q");
    let mut lines = std::io::stdin().lock().lines();
    loop {
        print!("> ");
        std::io::stdout().flush()?;
        let Some(line) = lines.next() else {
            return Ok(false);
        };
        let line = line?;
        let words: Vec<&str> = line.split_whitespace().collect();
        match words[..] {
            [] => {}
            ["c"] => return Ok(true),
            ["q"] => return Ok(false),
            ["bt"] => print_all(&target.frames()?),
            ["regs"] => println!("{}", target.registers()?),
            ["x", at, ref size @ ..] => match show(target, at, size.first()) {
                Ok(bytes) => println!("{bytes}"),
                Err(why) => println!("{why}"),
            },
            _ => println!("bt, regs, x ADDRESS [BYTES], c, q"),
        }
    }
}

fn show(target: &Target, at: &str, size: Option<&&str>) -> Result<String, Failure> {
    let at = u64::from_str_radix(at.trim_start_matches("0x"), 16)?;
    let bytes = target.read(at, size.map_or(Ok(64), |size| size.parse())?)?;
    let lines = bytes.chunks(16).enumerate().map(|(row, bytes)| {
        let hex: Vec<String> = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        let row = at + 16 * row as u64;
        format!("{row:#x}: {:47}  {}", hex.join(" "), bytes.escape_ascii())
    });
    Ok(lines.collect::<Vec<_>>().join("\n"))
}

impl Stop {
    fn name(&self) -> String {
        match self.signal {
            libc::SIGILL => "SIGILL".into(),
            libc::SIGTRAP => "SIGTRAP".into(),
            libc::SIGABRT => "SIGABRT".into(),
            libc::SIGBUS => "SIGBUS".into(),
            libc::SIGFPE => "SIGFPE".into(),
            libc::SIGSEGV => "SIGSEGV".into(),
            libc::SIGSYS => "SIGSYS".into(),
            signal => format!("signal {signal}"),
        }
    }
}
