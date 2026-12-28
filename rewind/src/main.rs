//! Rewind's host tool: marks a machine of a standalone VMM, rewinds it, and
//! checks with the oracle that it is back where it was.

mod cycle;
mod devices;
mod idle;
mod kept;
mod memory;
mod refusals;
mod standalone;
mod tally;
mod working;

use std::path::PathBuf;
use std::time::Duration;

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
    /// Rewind the machine of a VMM that runs already, by its private socket.
    Attach {
        orders: PathBuf,
        /// As for a machine of its own.
        #[arg(long)]
        copy_back: bool,
        #[command(flatten)]
        working: working::Working,
    },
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
    /// Rewind a machine that works, marked wherever it is.
    Working {
        #[command(flatten)]
        files: standalone::Files,
        #[command(flatten)]
        working: working::Working,
    },
    /// Change all that a machine's devices have, and rewind it.
    Devices {
        #[command(flatten)]
        files: standalone::Files,
        #[arg(long, default_value_t = 20)]
        rounds: u64,
    },
    /// Bring each refusal about.
    Refusals {
        #[command(flatten)]
        files: standalone::Files,
    },
    /// Have the host module put memory of the machine away: the whole host's
    /// module, so only with nobody else on the host.
    PutAway {
        #[command(flatten)]
        files: standalone::Files,
    },
    /// What pages that are copied back mean for all else that is done with a
    /// machine and its memory.
    Kept {
        #[command(flatten)]
        files: standalone::Files,
    },
    /// Have a rewind fail part way.
    Torn {
        #[command(flatten)]
        files: standalone::Files,
    },
    /// Boot a disk that runs the host module's tests (`module-suite`).
    Suite {
        #[command(flatten)]
        files: standalone::Files,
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
        Flags::Machine(Machine::Working { files, working }) => working::run(&files, &working).await,
        Flags::Machine(Machine::Devices { files, rounds }) => devices::run(&files, rounds).await,
        Flags::Machine(Machine::Refusals { files }) => refusals::run(&files).await,
        Flags::Machine(Machine::Suite { files }) => suite(&files).await,
        Flags::Machine(Machine::PutAway { files }) => refusals::put_away(&files).await,
        Flags::Machine(Machine::Kept { files }) => kept::run(&files).await,
        Flags::Machine(Machine::Torn { files }) => refusals::torn(&files).await,
        Flags::Attach {
            orders,
            copy_back,
            working,
        } => {
            let mut client = working::attached(orders).await;
            let (tally, ended) =
                working::rewinds(&mut client, &working, copy_back, working.seed).await;
            working::told(tally, &ended, &working)
        }
        Flags::Machine(Machine::Idle { files, seconds }) => {
            idle::run(&files, seconds).await;
            true
        }
    };
    std::process::exit(i32::from(!whole));
}

/// Whether the tests the machine runs by itself passed; what it says is printed.
async fn suite(files: &standalone::Files) -> bool {
    let odd = standalone::Odd {
        cpus: Some(4),
        ..Default::default()
    };
    let machine = standalone::Standalone::boot_odd(files, &odd).await;
    machine
        .wait_for("suite: over", Duration::from_secs(3600))
        .await;
    let said = machine.console();
    machine.end().await;
    println!("{said}");
    said.contains("suite: the tests passed") && said.contains("suite: unloaded")
}
