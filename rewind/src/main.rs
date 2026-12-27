//! Rewind's host tool: marks a machine of a standalone VMM, rewinds it, and
//! checks with the oracle that it is back where it was.

mod cycle;
mod idle;
mod memory;
mod standalone;

use clap::{Parser, Subcommand};

#[derive(Parser)]
enum Flags {
    /// Step A: a region of the host module's memory alone, no machine.
    Memory {
        #[arg(long, default_value_t = 1024)]
        mib: u64,
    },
    #[command(flatten)]
    Machine(Machine),
}

#[derive(Subcommand)]
enum Machine {
    /// Mark a machine once and rewind it again and again.
    Cycle {
        #[command(flatten)]
        files: standalone::Files,
        #[command(flatten)]
        cycle: cycle::Cycle,
    },
    /// Count how often an idle machine uses its disk.
    Idle {
        #[command(flatten)]
        files: standalone::Files,
        #[arg(long, default_value_t = 60)]
        seconds: u64,
    },
}

#[tokio::main]
async fn main() {
    let whole = match Flags::parse() {
        Flags::Memory { mib } => {
            memory::run(mib);
            true
        }
        Flags::Machine(Machine::Cycle { files, cycle }) => cycle::run(&files, &cycle).await,
        Flags::Machine(Machine::Idle { files, seconds }) => {
            idle::run(&files, seconds).await;
            true
        }
    };
    std::process::exit(i32::from(!whole));
}

/// The median, the 99th percentile and the most of `values`.
fn spread(mut values: Vec<u64>) -> String {
    values.sort_unstable();
    let at = |part: usize| values[(values.len() * part / 100).min(values.len() - 1)];
    format!("{:>8} {:>8} {:>8}", at(50), at(99), at(100))
}
