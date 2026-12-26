use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The inputs worth mutating, in the order they were found, in memory and on
/// disk: one file per input named by its content hash, and `index.tsv` with
/// one line per input:
///
/// `name  parent  new_edges  execution  found_ms`
///
/// Every column but the last is the same on every run with the same seed.
pub struct Corpus {
    dir: PathBuf,
    index: File,
    names: BTreeSet<String>,
    entries: Vec<Entry>,
}

pub struct Entry {
    pub name: String,
    pub input: Vec<u8>,
    /// Edges it was the first to hit.
    pub new_edges: usize,
}

/// How an input was found.
pub struct Origin<'a> {
    pub parent: Option<&'a str>,
    pub new_edges: usize,
    pub execution: u64,
    pub found: Duration,
}

impl Corpus {
    /// Starts an empty corpus in `dir`. Fails if `dir` already holds one, so
    /// that two campaigns are never mixed.
    pub fn create(dir: &Path) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        Ok(Self {
            index: File::create_new(dir.join("index.tsv"))?,
            dir: dir.to_owned(),
            names: BTreeSet::new(),
            entries: Vec::new(),
        })
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Adds an input, unless the same bytes are already there.
    pub fn add(&mut self, input: &[u8], origin: &Origin) -> io::Result<()> {
        let name = content_name(input);
        if !self.names.insert(name.clone()) {
            return Ok(());
        }
        fs::write(self.dir.join(&name), input)?;
        writeln!(
            self.index,
            "{name}\t{}\t{}\t{}\t{}",
            origin.parent.unwrap_or("-"),
            origin.new_edges,
            origin.execution,
            origin.found.as_millis()
        )?;
        self.entries.push(Entry {
            name,
            input: input.to_vec(),
            new_edges: origin.new_edges,
        });
        Ok(())
    }
}

/// The file name for some content: its 128-bit FNV-1a hash.
pub fn content_name(content: &[u8]) -> String {
    let mut hash: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    for byte in content {
        hash = (hash ^ u128::from(*byte)).wrapping_mul(0x0100_0000_0000_0000_0000_013b);
    }
    format!("{hash:032x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_matches_the_published_vectors() {
        assert_eq!(content_name(b""), "6c62272e07bb014262b821756295c58d");
        assert_eq!(content_name(b"a"), "d228cb696f1a8caf78912b704e4a8964");
    }
}
