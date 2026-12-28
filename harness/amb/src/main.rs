//! The host's half of `guess` and `fail` (guest/amb.rs), and the same search by a machine for each step of it.

mod block;
mod search;
// The machine that Rewind's host tool runs, as it is.
#[allow(dead_code)]
#[path = "../../../rewind/src/standalone.rs"]
mod standalone;
mod stock;

use clap::Parser;

#[derive(Parser)]
enum Flags {
    /// Run a program that guesses and fails in a machine of a VMM of our own, until it ends or the search does.
    Solve {
        #[command(flatten)]
        files: standalone::Files,
        #[command(flatten)]
        search: search::Search,
    },
    /// Search for the queens on the installed Virtax, by its public API alone: a machine for each queen that is tried.
    Stock(stock::Stock),
}

#[tokio::main]
async fn main() {
    let ended = match Flags::parse() {
        Flags::Solve { files, search } => search::run(&files, &search).await,
        Flags::Stock(stock) => stock::run(&stock).await,
    };
    if let Err(why) = ended {
        println!("amb: {why}");
        std::process::exit(1);
    }
}
