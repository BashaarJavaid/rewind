//! The same search on the installed Virtax through its public API: each queen is tried in a new machine from the point
//! of its parent, by one exec, and a machine whose queen is safe gets a point of its own. The host drives the search and
//! knows the way, as a program has no way to ask for this from inside. The queens are processes of the machine's own
//! command, not of the exec: on 0.1.21 what an exec started is killed in a machine from a point.
//!
//! One machine runs at a time, as in `search`. What speaks for this side: a machine is stopped and removed beside the
//! search, and all points at its end, neither of which it waits for.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use tokio::task::JoinSet;
use tokio_stream::StreamExt;
use virtax::{
    Arrival, Client, DiskId, Error, Exec, MachineId, PointId, PointState, RemoveDisks, Size, Typed,
    Written,
};

const PATIENCE: Duration = Duration::from_secs(60);
/// The label of all that is made here.
const LABEL: (&str, &str) = ("amb", "baseline");

#[derive(clap::Args)]
pub struct Stock {
    /// A disk of an image with a shell; the first machine gets a copy.
    #[arg(long)]
    image: String,
    /// guest/queens.rs, built.
    #[arg(long)]
    queens: PathBuf,
    #[arg(long, default_value_t = 6)]
    n: u32,
}

fn told(error: Error) -> String {
    error.to_string()
}

/// Runs `command` in the machine's shell: what it wrote, both ways.
async fn shell(client: &Client, machine: &MachineId, command: &str) -> Result<String, String> {
    let run = async {
        let typed = tokio_stream::once(Typed::End);
        let exec = Exec::new(["sh", "-c", command]);
        let mut written = client.machine(machine).exec(exec, typed).await?;
        let mut said = Vec::new();
        while let Some(written) = written.next().await {
            if let Written::Output(bytes) | Written::Errors(bytes) = written? {
                said.extend(bytes);
            }
        }
        Ok(String::from_utf8_lossy(&said).trim().to_owned())
    };
    let said = tokio::time::timeout(PATIENCE, run).await;
    said.map_err(|_| format!("{command}: no end in {PATIENCE:?}"))?
        .map_err(told)
}

/// The search, and what is to be removed after it.
struct Searching {
    client: Client,
    points: Vec<PointId>,
    leaving: JoinSet<Result<(), Error>>,
    disk: Duration,
    start: Duration,
    exec: Duration,
    /// Of `exec`, the queen's own time.
    queen: Duration,
    capture: Duration,
    tried: u64,
    captured: u64,
}

impl Searching {
    /// Takes what came of a start: the machine, which has no net, or its disk away again.
    async fn arrived(
        &mut self,
        disk: DiskId,
        came: Result<Arrival, Error>,
    ) -> Result<MachineId, String> {
        let machine = match came {
            Ok(Arrival::Arrived(machine)) => machine,
            Ok(other) => return Err(format!("a machine did not start: {other:?}")),
            Err(why) => {
                let _ = self.client.disk(&disk).remove().await;
                return Err(told(why));
            }
        };
        if machine.shape.nets().next().is_some() {
            self.leave(machine.id);
            return Err("a machine has a net".into());
        }
        Ok(machine.id)
    }

    /// Stops and removes a machine beside all else.
    fn leave(&mut self, machine: MachineId) {
        let client = self.client.clone();
        self.leaving.spawn(async move {
            client.machine(&machine).stop().force().wait().await?;
            let machine = client.machine(&machine);
            machine.remove().disks(RemoveDisks::All).await?;
            Ok(())
        });
    }

    async fn point(&mut self, machine: &MachineId) -> Result<PointId, String> {
        let capture = self.client.machine(machine).capture();
        let point = capture.name("amb").label(LABEL.0, LABEL.1).wait().await;
        let point = point.map_err(told)?;
        self.points.push(point.id.clone());
        match point.state {
            PointState::Failed { why } => Err(format!("a point is not kept: {why}")),
            _ => Ok(point.id),
        }
    }

    /// A machine that has served no order yet.
    async fn first(&mut self, stock: &Stock) -> Result<MachineId, String> {
        let disk = self.client.disk(stock.image.clone()).copy().wait().await;
        let disk = disk.map_err(told)?.id;
        let command = format!(
            "until [ -e /tmp/go ]; do sleep 0.1; done; exec /tmp/queens {} served",
            stock.n
        );
        let machines = self.client.machines();
        let machine = machines
            .create_oci(&disk, Size::default())
            .command(["sh", "-c", &command])
            .name("amb: first")
            .label(LABEL.0, LABEL.1)
            .wait()
            .await;
        let machine = self.arrived(disk, machine).await?;
        let queens = std::fs::read(&stock.queens).map_err(|error| error.to_string())?;
        let fs = self.client.machine(&machine).fs();
        let bytes = tokio_stream::once(queens);
        let written = fs
            .write("/tmp/queens".as_bytes(), bytes, Some(0o755), None)
            .await;
        written.map_err(told)?;
        let ready = "ls -d /sys/class/net/*/device 2>/dev/null | wc -l; touch /tmp/go; sync; until [ -p /tmp/answer ]; do sleep 0.1; done";
        let nets = shell(&self.client, &machine, ready).await?;
        match nets.as_str() {
            "0" => Ok(machine),
            _ => Err(format!("the first machine is not as it should be: {nets}")),
        }
    }

    /// Tries a queen in a machine of its own, from `point`: what the machine answers.
    async fn tried(
        &mut self,
        point: &PointId,
        row: u32,
        column: u32,
    ) -> Result<(MachineId, String), String> {
        let began = Instant::now();
        let disk = self.client.point(point).boot_disk().await.map_err(told)?.id;
        self.disk += began.elapsed();
        let began = Instant::now();
        let machines = self.client.machines();
        let machine = machines
            .create_from_point(point, &disk)
            .name("amb: a queen")
            .label(LABEL.0, LABEL.1)
            .wait()
            .await;
        let machine = self.arrived(disk, machine).await?;
        self.start += began.elapsed();
        let began = Instant::now();
        // The guest's own clock, before and after: what of the exec is the queen's.
        let order = format!(
            "read a b </proc/uptime; echo {row} {column} >/tmp/order; read answer </tmp/answer; read c d </proc/uptime; echo $a $c $answer"
        );
        let answer = shell(&self.client, &machine, &order).await;
        self.exec += began.elapsed();
        let answer = answer.and_then(|said| {
            let mut words = said.splitn(3, ' ');
            let mut clock = || words.next()?.parse::<f64>().ok();
            let (Some(from), Some(to)) = (clock(), clock()) else {
                return Err(format!("a machine answered: {said:?}"));
            };
            self.queen += Duration::from_secs_f64((to - from).max(0.0));
            Ok(words.next().unwrap_or_default().to_owned())
        });
        self.tried += 1;
        match answer {
            Ok(answer) => Ok((machine, answer)),
            Err(why) => {
                self.leave(machine);
                Err(why)
            }
        }
    }

    /// Depth first: the solution, if there is one.
    async fn solution(&mut self, first: PointId, n: u32) -> Result<Option<String>, String> {
        // The point after each queen that stands, and the next column to try from there.
        let mut way = vec![(first, 0)];
        while let Some((point, column)) = way.last_mut() {
            if *column == n {
                way.pop();
                continue;
            }
            let (point, tried) = (point.clone(), *column);
            *column += 1;
            let row = way.len() as u32 - 1;
            let (machine, answer) = self.tried(&point, row, tried).await?;
            let next = match answer.as_str() {
                "attacked" => None,
                "safe" => {
                    let began = Instant::now();
                    let next = self.point(&machine).await;
                    self.capture += began.elapsed();
                    self.captured += 1;
                    Some(next)
                }
                _ => {
                    self.leave(machine);
                    return match answer.starts_with("queens: solution") {
                        true => Ok(Some(answer)),
                        false => Err(format!("a machine answered: {answer:?}")),
                    };
                }
            };
            self.leave(machine);
            if let Some(next) = next {
                way.push((next?, 0));
            }
        }
        Ok(None)
    }
}

pub async fn run(stock: &Stock) -> Result<(), String> {
    let mut searching = Searching {
        client: Client::from_env().await.map_err(told)?,
        points: Vec::new(),
        leaving: JoinSet::new(),
        disk: Duration::ZERO,
        start: Duration::ZERO,
        exec: Duration::ZERO,
        queen: Duration::ZERO,
        capture: Duration::ZERO,
        tried: 0,
        captured: 0,
    };
    let found = search(&mut searching, stock).await;
    let Searching {
        client,
        points,
        mut leaving,
        ..
    } = searching;
    let mut left = 0;
    while let Some(gone) = leaving.join_next().await {
        if let Err(why) = gone.expect("a removal does not panic") {
            left += 1;
            println!("a machine is left (label {}={}): {why}", LABEL.0, LABEL.1);
        }
    }
    for point in points {
        if let Err(why) = client.point(&point).remove().await {
            left += 1;
            println!("a point is left: {point}: {why}");
        }
    }
    println!("removed all machines, disks and points but {left}");
    found
}

async fn search(searching: &mut Searching, stock: &Stock) -> Result<(), String> {
    let machine = searching.first(stock).await?;
    let first = searching.point(&machine).await;
    searching.leave(machine);
    let first = first?;
    let began = Instant::now();
    let found = searching.solution(first, stock.n).await?;
    let took = began.elapsed().as_secs_f64();
    let mean = |all: Duration, of: u64| all.as_secs_f64() * 1000.0 / of.max(1) as f64;
    println!(
        "baseline: nodes={} time={took:.2}s nodes/s={:.1} points={} mean: disk={:.0}ms start={:.0}ms exec={:.0}ms (the queen's {:.0}ms) capture={:.0}ms",
        searching.tried,
        searching.tried as f64 / took,
        searching.captured,
        mean(searching.disk, searching.tried),
        mean(searching.start, searching.tried),
        mean(searching.exec, searching.tried),
        mean(searching.queen, searching.tried),
        mean(searching.capture, searching.captured),
    );
    println!("  {}", found.ok_or("there is no solution")?);
    Ok(())
}
