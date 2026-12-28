//! A depth-first search over one mark. The machine is marked at the first guess. At a `fail` it is put back there, the
//! latest guess is given its next number, and the guesses before it are answered as they were: the way to the latest
//! guess is run again, not restored. That is right only for a program that asks the same questions when it is given the
//! same answers. One that asks for another `n` on the way, or fails there, ends the search; a program that differs in
//! what the host does not see, and is wrong for it, is not noticed.

use std::time::{Duration, Instant};

use tonic::transport::Channel;
use virtax_host_module::MemoryName;
use virtax_vmm::vmm_client::VmmClient;
use virtax_vmm::{MarkRequest, RewindRequest, WaitRequest};

use crate::block::Block;
use crate::standalone::{Files, Standalone};

const GUESS: u32 = 0x10;
const FAIL: u32 = 0x11;
/// The most guesses on one way.
const MOST: usize = 64;
const SILENT: Duration = Duration::from_secs(30);

/// All from memory, and nothing left to write: a rewind is refused once the machine used its disk.
const LOAD: &str = "mount -t tmpfs tmpfs /tmp && cp -r /amb /tmp && sync && mount -o remount,ro / && echo $(ls -d /sys/class/net/*/device 2>/dev/null | wc -l) network devices";
const OVER: &str = "amb-over-2:";

#[derive(clap::Args)]
pub struct Search {
    /// Look at every so many rewinds with the oracle; 0 for at the end alone.
    #[arg(long, default_value_t = 0)]
    check: u64,
    /// What to run in the guest, from /tmp/amb: a program and its words.
    #[arg(long)]
    program: String,
}

/// A guess on the way to where the machine is.
struct Guess {
    n: u32,
    answer: u32,
}

/// One search: the machine, and what it was told on the way.
struct Searching<'a> {
    machine: &'a Standalone,
    vmm: VmmClient<Channel>,
    way: Vec<Guess>,
    /// How many of `way` the machine was told since it was last put back.
    told: usize,
    /// The oracle's hash at the mark.
    mark: Vec<u8>,
    check: u64,
    began: Instant,
    tried: u64,
    again: u64,
    rewinds: u64,
    exact: u64,
    rewinding: Duration,
    pages: u64,
    /// The machine's own time from an answer to what it says next: right after a rewind, and else.
    first: Duration,
    later: Duration,
}

enum Said {
    Byte(u32),
    /// The program ended, with this status.
    Over(String),
}

impl Searching<'_> {
    /// The next byte at the port, or the end of the program.
    async fn hear(&mut self) -> Result<Said, String> {
        let since = Instant::now();
        let mut vmm = self.vmm.clone();
        let mut wait = std::pin::pin!(vmm.wait(WaitRequest {}));
        while since.elapsed() < SILENT {
            tokio::select! {
                biased;
                byte = &mut wait => {
                    let byte = byte.map_err(|status| status.message().to_owned())?;
                    return Ok(Said::Byte(byte.into_inner().byte));
                }
                () = tokio::time::sleep(Duration::from_millis(20)) => {}
            }
            if let Some((_, after)) = self.machine.console().split_once(OVER)
                && let Some((status, _)) = after.split_once('\n')
            {
                return Ok(Said::Over(status.trim().to_owned()));
            }
        }
        Err(format!("the program said nothing for {SILENT:?}"))
    }

    async fn byte(&mut self) -> Result<u32, String> {
        match self.hear().await? {
            Said::Byte(byte) => Ok(byte),
            Said::Over(status) => Err(format!("the program ended with {status} and never guessed")),
        }
    }

    /// Puts the machine back to its mark.
    async fn rewind(&mut self, hash: bool) -> Result<(), String> {
        let began = Instant::now();
        let request = RewindRequest {
            hash,
            copy_back: self.machine.copy_back,
            ..Default::default()
        };
        let reply = self.vmm.rewind(request).await;
        let reply = reply
            .map_err(|status| format!("the rewind failed: {}", status.message()))?
            .into_inner();
        if !reply.refused.is_empty() {
            return Err(format!("the rewind was refused: {}", reply.refused));
        }
        if hash {
            if reply.state_hash != self.mark {
                return Err("the oracle: the machine is not back at its mark".into());
            }
            self.exact += 1;
        }
        self.rewinding += began.elapsed();
        self.rewinds += 1;
        self.pages += reply.dirty_pages;
        self.told = 0;
        Ok(())
    }

    /// Answers what the machine says until the program ends: its status.
    async fn until_over(&mut self, block: &Block) -> Result<String, String> {
        // The first guess was heard already, and the machine marked there.
        let mut said = Said::Byte(GUESS);
        loop {
            let place = self.told + 1;
            match (said, self.way.get(self.told)) {
                (Said::Over(status), None) => return Ok(status),
                (Said::Byte(GUESS), guessed) => {
                    let n = block.n();
                    match guessed {
                        Some(guess) if guess.n != n => {
                            return Err(format!(
                                "the program is not the same each time: its guess {place} was of {} and is now of {n}",
                                guess.n
                            ));
                        }
                        Some(_) => self.again += 1,
                        None if n == 0 => return Err(format!("guess {place} is of no number")),
                        None if self.way.len() == MOST => {
                            return Err(format!(
                                "guess {place} is refused: a way has at most {MOST} guesses"
                            ));
                        }
                        None => {
                            self.way.push(Guess { n, answer: 0 });
                            self.tried += 1;
                        }
                    }
                    block.answer(self.way[self.told].answer);
                    self.told += 1;
                }
                (Said::Byte(FAIL), None) => {
                    while self.way.pop_if(|last| last.answer + 1 == last.n).is_some() {}
                    let Some(last) = self.way.last_mut() else {
                        return Err(
                            "there is no solution: every number of every guess failed".into()
                        );
                    };
                    last.answer += 1;
                    self.tried += 1;
                    let hash = self.check != 0 && (self.rewinds + 1).is_multiple_of(self.check);
                    self.rewind(hash).await?;
                    // The machine is at its first guess again, and says nothing more before it is answered.
                    block.answer(self.way[0].answer);
                    self.told = 1;
                    self.again += u64::from(self.way.len() > 1);
                }
                (Said::Byte(FAIL), Some(_)) => {
                    return Err(format!(
                        "the program is not the same each time: it fails where it made guess {place}"
                    ));
                }
                (Said::Over(_), Some(_)) => {
                    return Err(format!(
                        "the program is not the same each time: it ended where it made guess {place}"
                    ));
                }
                (Said::Byte(byte), _) => return Err(format!("the guest said {byte:#x}")),
            }
            let answered = Instant::now();
            let first = self.told == 1;
            said = self.hear().await?;
            match first {
                true => self.first += answered.elapsed(),
                false => self.later += answered.elapsed(),
            }
        }
    }

    fn told(&self) {
        let took = self.began.elapsed().as_secs_f64();
        let mean = |all: Duration, of: u64| all.as_secs_f64() * 1000.0 / of.max(1) as f64;
        println!(
            "search: nodes={} time={took:.2}s nodes/s={:.1} rewinds={} exact={}/{} replayed={} way={} mean: pages={} rewind={:.2}ms first-step={:.2}ms later-step={:.2}ms",
            self.tried,
            self.tried as f64 / took,
            self.rewinds,
            self.exact,
            self.rewinds.checked_div(self.check).unwrap_or(0),
            self.again,
            self.way.len(),
            self.pages / self.rewinds.max(1),
            mean(self.rewinding, self.rewinds),
            mean(self.first, self.rewinds + 1),
            mean(self.later, self.tried + self.again - self.rewinds - 1),
        );
    }
}

pub async fn run(files: &Files, search: &Search) -> Result<(), String> {
    let machine = Standalone::boot(files).await;
    let ended = searched(&machine, search).await;
    if ended.is_err() {
        machine.print_console();
    }
    machine.end().await;
    ended
}

async fn searched(machine: &Standalone, search: &Search) -> Result<(), String> {
    let loaded = machine.run("loaded", LOAD).await;
    if loaded != "0 network devices" {
        return Err(format!("the guest is not as it should be: {loaded}"));
    }
    let start = format!(
        "{{ {{ /tmp/amb/{}; echo amb-over-$((1 + 1)): $?; }} >/dev/ttyS0 2>&1 & }} && echo started",
        search.program
    );
    machine.run("started", &start).await;
    let mut searching = Searching {
        vmm: machine.client.clone(),
        machine,
        way: Vec::new(),
        told: 0,
        mark: Vec::new(),
        check: search.check,
        began: Instant::now(),
        tried: 0,
        again: 0,
        rewinds: 0,
        exact: 0,
        rewinding: Duration::ZERO,
        pages: 0,
        first: Duration::ZERO,
        later: Duration::ZERO,
    };
    let mut at = 0;
    for place in 0..8 {
        at |= u64::from(searching.byte().await?) << (8 * place);
    }
    let first = searching.byte().await?;
    if first != GUESS {
        return Err(format!("byte {first:#x} in place of a first guess"));
    }
    let name = MemoryName::try_from(format!("rewind-{}", std::process::id()))
        .map_err(|error| format!("{error:?}"))?;
    let block = Block::at(&name, at)?;
    let marked = searching.vmm.mark(MarkRequest { hash: true }).await;
    let marked = marked.map_err(|status| format!("the mark: {}", status.message()))?;
    searching.mark = marked.into_inner().state_hash;
    searching.began = Instant::now();

    let ended = searching.until_over(&block).await;
    searching.told();
    let console = machine.console();
    let after = console
        .split_once("rewind-started-42:")
        .map_or("", |(_, after)| after);
    let printed: Vec<_> = after
        .lines()
        // The shell's prompt may stand before it.
        .filter_map(|line| Some(line[line.find("queens: ").or(line.find("odd: "))?..].trim()))
        .collect();
    println!("the program printed {} lines", printed.len());
    printed.iter().for_each(|line| println!("  {line}"));
    // Whatever ended it, the machine is whole: it goes back to its mark once more.
    searching.rewind(true).await?;
    println!("put back to the first guess at the end: exact");
    match ended?.as_str() {
        "0" => Ok(()),
        status => Err(format!("the program ended with {status}")),
    }
}
