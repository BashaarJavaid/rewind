use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::corpus::content_name;

/// Crashes grouped by key, with the smallest input of each group. On disk a
/// group is two files named by the hash of its key: `.input` and `.key`.
pub struct Triage {
    dir: PathBuf,
    groups: BTreeMap<String, CrashGroup>,
}

pub struct CrashGroup {
    /// The smallest input seen with this key.
    pub input: Vec<u8>,
    /// The execution that first hit it, counting from 1.
    pub first_execution: u64,
}

impl Triage {
    pub fn create(dir: &Path) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        Ok(Self {
            dir: dir.to_owned(),
            groups: BTreeMap::new(),
        })
    }

    pub fn groups(&self) -> &BTreeMap<String, CrashGroup> {
        &self.groups
    }

    pub fn record(&mut self, key: String, input: &[u8], execution: u64) -> io::Result<()> {
        let path = self.dir.join(content_name(key.as_bytes()));
        if let Some(group) = self.groups.get_mut(&key) {
            if input.len() < group.input.len() {
                fs::write(path.with_extension("input"), input)?;
                group.input = input.to_vec();
            }
            return Ok(());
        }
        fs::write(path.with_extension("key"), &key)?;
        fs::write(path.with_extension("input"), input)?;
        self.groups.insert(
            key,
            CrashGroup {
                input: input.to_vec(),
                first_execution: execution,
            },
        );
        Ok(())
    }
}
