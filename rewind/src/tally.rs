//! What came of a run of rewinds: whether each was exact, and how long it took.

use std::collections::BTreeMap;

use virtax_vmm::{MarkReply, RewindReply};

/// The order of the hashes in a state hash (`vmm.proto`, MarkReply).
const CLASSES: [&str; 5] = ["memory", "cpu", "tsc", "chips", "devices"];

/// The classes whose hashes differ.
fn differing(mark: &[u8], now: &[u8]) -> Vec<&'static str> {
    if mark.len() != 32 * CLASSES.len() || now.len() != mark.len() {
        return vec!["no hash"];
    }
    CLASSES
        .into_iter()
        .zip(mark.chunks(32).zip(now.chunks(32)))
        .filter_map(|(class, (mark, now))| (mark != now).then_some(class))
        .collect()
}

#[derive(Default)]
pub struct Tally {
    pub done: u64,
    pub exact: u64,
    /// The pages kept to be copied back, after the last rewind.
    pub kept: u64,
    wrong: BTreeMap<String, u64>,
    times: [Vec<u64>; 9],
}

impl Tally {
    /// Counts `reply`, whose order took `wall` us after the machine ran for
    /// `ran` us, and says why it was refused, if it was.
    pub fn count(
        &mut self,
        mark: &MarkReply,
        reply: &RewindReply,
        wall: u64,
        ran: u64,
    ) -> Result<(), String> {
        if !reply.refused.is_empty() {
            return Err(format!("refused: {}", reply.refused));
        }
        self.done += 1;
        self.kept = reply.kept_pages;
        if !mark.state_hash.is_empty() {
            match differing(&mark.state_hash, &reply.state_hash) {
                same if same.is_empty() => self.exact += 1,
                classes => *self.wrong.entry(classes.join(" ")).or_default() += 1,
            }
        }
        let micros = reply.micros.unwrap_or_default();
        let steps = [
            micros.pause,
            micros.release,
            micros.devices,
            micros.cpu,
            micros.resume,
        ];
        let sum = steps.iter().sum();
        let all = [&steps[..], &[sum, wall, ran, reply.dirty_pages]].concat();
        for (times, value) in self.times.iter_mut().zip(all) {
            times.push(value);
        }
        Ok(())
    }

    pub fn print_exact(&self) {
        println!("{}/{} exact", self.exact, self.done);
        for (classes, count) in &self.wrong {
            println!("MISMATCH in {classes}: {count} of {}", self.done);
        }
        if self.kept > 0 {
            println!("kept to be copied back: {} pages", self.kept);
        }
    }

    pub fn print_times(self) {
        if self.done == 0 {
            return;
        }
        println!("{:>9} {:>8} {:>8} {:>8}", "us", "median", "p99", "max");
        let names = [
            "pause", "release", "devices", "cpu", "resume", "total", "call", "run", "(pages)",
        ];
        for (name, mut values) in names.into_iter().zip(self.times) {
            values.sort_unstable();
            let at = |part: usize| values[(values.len() * part / 100).min(values.len() - 1)];
            println!("{name:>9} {:>8} {:>8} {:>8}", at(50), at(99), at(100));
        }
    }
}
