//! Runs one campaign against the fake target, from an empty seed input.
//!
//! `cargo run --release --example fake_campaign -- SEED EXECUTIONS on|off DIR`

use std::error::Error;
use std::io;
use std::path::PathBuf;

use fuzz_core::fake::FakeExecutor;
use fuzz_core::{Config, Fuzzer};

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [seed, executions, feedback, dir] = args.as_slice() else {
        return Err("usage: fake_campaign SEED EXECUTIONS on|off DIR".into());
    };
    let feedback = match feedback.as_str() {
        "on" => true,
        "off" => false,
        other => return Err(format!("feedback is on or off, not {other}").into()),
    };
    let executions: u64 = executions.parse()?;
    let config = Config {
        seed: seed.parse()?,
        max_len: 4096,
        feedback,
    };

    let mut executor = FakeExecutor::new(65536);
    let mut fuzzer = Fuzzer::new(config, &PathBuf::from(dir))?;
    fuzzer.add_seed(&mut executor, b"")?;
    fuzzer.run(
        &mut executor,
        |stats| stats.executions >= executions,
        &mut io::stdout(),
    )?;

    let stats = fuzzer.stats();
    println!("total: {stats}");
    println!(
        "wall time per execution, fake target included: {:.2} us",
        stats.elapsed.as_secs_f64() * 1e6 / stats.executions as f64
    );
    for (key, crash) in fuzzer.crashes() {
        println!(
            "crash {key:?}: first at execution {}, smallest input {:?}",
            crash.first_execution,
            String::from_utf8_lossy(&crash.input)
        );
    }
    Ok(())
}
