//! Points as corpus: the fuzz loop on machines of a running Virtax, each started from a point and rewound after each
//! input. What the loop finds is kept as points: see `fuzz`, which runs this.

mod campaign;
mod cluster;
#[path = "../../exec/src/guest.rs"]
mod guest;
mod pointed;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Parser;

use cluster::Cluster;
use pointed::Vmm;

#[derive(Parser)]
enum Words {
    /// Boots a target and takes the point that campaigns begin at, once its harness says READY.
    Base {
        /// The disk, of an image, that the machine gets a copy of.
        #[arg(long)]
        image: String,
        /// The guest's tracer, which every point has with it.
        #[arg(long)]
        tracer: PathBuf,
        /// What the target's build left.
        target: PathBuf,
    },
    /// Fuzzes on one or several machines from a point.
    Run {
        #[command(flatten)]
        words: campaign::Words,
    },
    /// Saves the state of a point's target after one input, as a point to start campaigns from.
    State {
        #[arg(long)]
        point: String,
        input: PathBuf,
    },
    /// How many edges a campaign reached and none of the others did, by the directories they left.
    Compare { one: PathBuf, others: Vec<PathBuf> },
}

fn base(cluster: &Cluster, image: &str, tracer: &Path, target: &Path) -> Result<(), String> {
    let files = std::fs::read_dir(target).map_err(|error| error.to_string())?;
    let mut files: Vec<_> = files
        .filter_map(Result::ok)
        .map(|file| file.path())
        .collect();
    files.retain(|file| file.is_file());
    files.push(tracer.to_owned());
    let files: Vec<&Path> = files.iter().map(PathBuf::as_path).collect();
    let machine = cluster.boot(image, &files)?;
    let block = Vmm::of(&machine)?.ready()?;
    println!("READY; the harness's block is at guest-physical {block:#x}");
    let name = target.file_name().unwrap_or_default().to_string_lossy();
    let point = machine.capture("base", &format!("base: {name}"), block)?;
    println!("base point: {point}");
    Ok(())
}

fn main() -> Result<ExitCode, String> {
    let words = Words::parse();
    let runtime = tokio::runtime::Runtime::new().map_err(|error| error.to_string())?;
    let cluster = || Cluster::new(runtime.handle());
    let well = match words {
        Words::Base {
            image,
            tracer,
            target,
        } => base(&cluster()?, &image, &tracer, &target).map(|()| true)?,
        Words::Run { words } => campaign::run(&cluster()?, &words)?,
        Words::State { point, input } => {
            println!(
                "state point: {}",
                campaign::state(&cluster()?, &point, &input)?
            );
            true
        }
        Words::Compare { one, others } => {
            let edges = campaign::only(&one, &others)?;
            let others: Vec<_> = others.iter().map(|dir| dir.display().to_string()).collect();
            println!(
                "{} and not {}: {edges} edges",
                one.display(),
                others.join(" or ")
            );
            true
        }
    };
    Ok(match well {
        true => ExitCode::SUCCESS,
        false => ExitCode::FAILURE,
    })
}
