//! Whose a page of guest memory was at the mark: what the harness told of it (harness/src/pages.rs), for people.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Class {
    Target,
    Unknown,
    Kernel,
    Cache,
    Other,
    Harness,
}

pub const CLASSES: [Class; 6] = [
    Class::Target,
    Class::Unknown,
    Class::Kernel,
    Class::Cache,
    Class::Other,
    Class::Harness,
];

impl Class {
    pub fn name(self) -> &'static str {
        match self {
            Self::Target => "target",
            Self::Unknown => "unknown",
            Self::Kernel => "kernel",
            Self::Cache => "page cache",
            Self::Other => "another process",
            Self::Harness => "the harness",
        }
    }
}

/// AddressSanitizer's shadow in a process of x86-64 Linux (LLVM 22: compiler-rt/lib/asan/asan_mapping.h).
const SHADOW: Range<u64> = 0x7fff_7000..0x1000_7fff_8000;
/// Its heap is one place of 4 TiB wherever the kernel puts it (asan_allocator.h, kAllocatorSize), of which most is
/// kept with no right to it, in pieces of far more than this.
const HEAP: u64 = 4 << 40;
const KEPT: u64 = 1 << 30;

const PROGRAM: &str = "program's file";

/// One line of /proc/PID/maps.
struct Map<'a> {
    process: &'a str,
    name: &'a str,
    at: Range<u64>,
    rights: &'a str,
    path: String,
}

impl<'a> Map<'a> {
    /// Of a harness's line: CLASS, process, its name, and the mapping. None for a line that is of no process.
    fn of(line: &'a str) -> Option<Self> {
        let mut parts = line.splitn(4, '\t').skip(1);
        let (process, name, map) = (parts.next()?, parts.next()?, parts.next()?);
        let mut words = map.split_ascii_whitespace();
        let (start, end) = words.next()?.split_once('-')?;
        let number = |digits| u64::from_str_radix(digits, 16).ok();
        Some(Self {
            process,
            name,
            at: number(start)?..number(end)?,
            rights: words.next()?,
            path: words.skip(3).collect::<Vec<_>>().join(" "),
        })
    }

    /// What it is to its process, all of whose mappings are `maps`.
    fn region(&self, maps: &[Self]) -> String {
        let of = || maps.iter().filter(|map| map.process == self.process);
        if self.path.is_empty() {
            let kept = || {
                of().filter(|map| {
                    map.rights == "---p" && map.path.is_empty() && map.at.end - map.at.start >= KEPT
                })
            };
            if of().any(|map| map.at.start == SHADOW.start) {
                if SHADOW.contains(&self.at.start) {
                    return "sanitizer's shadow".into();
                }
                let mut heap = kept()
                    .filter(|map| !SHADOW.contains(&map.at.start))
                    .map(|map| map.at.clone());
                if let Some(first) = heap.next()
                    && let Some(last) = heap.next_back()
                    && last.end - first.start >= HEAP
                    && (first.start..last.end).contains(&self.at.start)
                {
                    return "heap (sanitizer's)".into();
                }
            }
            // The kernel and the loader map a file's .bss right after its data.
            let file = of().find(|map| {
                map.at.end == self.at.start && map.path.starts_with('/') && map.rights == "rw-p"
            });
            return match file {
                Some(file) => match file.file() {
                    name if name == PROGRAM => "program's .bss".into(),
                    name => format!("{name}, .bss"),
                },
                None => "anonymous mapping".into(),
            };
        }
        match &*self.path {
            "[heap]" => "heap".into(),
            "[stack]" => "stack".into(),
            path if path.starts_with('/') => self.file(),
            path => path.into(),
        }
    }

    fn file(&self) -> String {
        let name = self.path.rsplit('/').next().unwrap_or(&self.path);
        // The kernel names a process by the first 15 bytes of its program's file.
        match name.as_bytes().get(..15).unwrap_or(name.as_bytes()) == self.name.as_bytes() {
            true => PROGRAM.into(),
            false => format!("file {name}"),
        }
    }
}

/// The owner of every page of the machine.
pub struct Owners {
    pages: Vec<u16>,
    owners: Vec<(Class, String)>,
    pub lines: String,
}

impl Owners {
    pub fn parse(told: &[u8]) -> Option<Self> {
        let (count, rest) = told.split_first_chunk()?;
        let (pages, lines) =
            rest.split_at_checked(usize::try_from(u64::from_le_bytes(*count)).ok()? * 2)?;
        let lines = String::from_utf8_lossy(lines).into_owned();
        let maps: Vec<_> = lines.lines().filter_map(Map::of).collect();
        let owner = |line: &str| {
            let (class, text) = line.split_once('\t')?;
            let class = match class {
                "target" => Class::Target,
                "unknown" => Class::Unknown,
                "kernel" => Class::Kernel,
                "cache" => Class::Cache,
                "other" => Class::Other,
                "harness" => Class::Harness,
                _ => return None,
            };
            if !text.contains('\t') {
                return Some((class, text.to_owned()));
            }
            let map = Map::of(line)?;
            let region = map.region(&maps);
            Some(match class {
                Class::Other => (class, format!("{}: {region}", map.name)),
                _ => (class, region),
            })
        };
        let owners = lines.lines().map(owner).collect::<Option<Vec<_>>>()?;
        let (pages, _) = pages.as_chunks();
        let pages: Vec<_> = pages.iter().map(|page| u16::from_le_bytes(*page)).collect();
        pages
            .iter()
            .all(|owner| usize::from(*owner) < owners.len())
            .then_some(Self {
                pages,
                owners,
                lines,
            })
    }

    pub fn of(&self, page: u64) -> (Class, &str) {
        let owner = usize::try_from(page)
            .ok()
            .and_then(|page| self.pages.get(page));
        owner.map_or(
            (Class::Unknown, "not a page the guest's kernel tells of"),
            |owner| {
                let (class, region) = &self.owners[usize::from(*owner)];
                (*class, region)
            },
        )
    }

    /// How many pages the class had.
    pub fn had(&self, class: Class) -> usize {
        let of = |owner: &&u16| self.owners[usize::from(**owner)].0 == class;
        self.pages.iter().filter(of).count()
    }

    /// How many of `pages` each region has; none of them is left out.
    pub fn count<'a>(&'a self, pages: &BTreeSet<u64>) -> BTreeMap<(Class, &'a str), u64> {
        let mut counts = BTreeMap::new();
        for page in pages {
            *counts.entry(self.of(*page)).or_default() += 1;
        }
        assert_eq!(
            counts.values().sum::<u64>(),
            pages.len() as u64,
            "every page is told of"
        );
        counts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_page_has_one_owner() {
        let target = "target\t12\tharness\t";
        let lines = format!(
            "unknown\tfree\nkernel\tslab\n\
             {target}7fff7000-8fff7000 rw-p 00000000 00:00 0 \n\
             {target}55c0-55d0 rw-p 00000000 00:17 8      /tmp/target/harness\n\
             {target}55d0-55e0 rw-p 00000000 00:00 0 \n\
             {target}55f0-5600 rw-p 00000000 00:00 0      [heap]\n\
             {target}7b0000000000-7b2000000000 ---p 00000000 00:00 0 \n\
             {target}7b2000000000-7b2000040000 rw-p 00000000 00:00 0 \n\
             {target}7b2000040000-7f0000000000 ---p 00000000 00:00 0 \n\
             {target}7f0000000000-7f0000002000 rw-p 00000000 00:00 0 \n\
             other\t7\ta shell\t7f00-7f10 r--p 00000000 fe:00 12      /lib/ld musl.so\n"
        );
        let mut told = 12u64.to_le_bytes().to_vec();
        for owner in [0u16, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 10] {
            told.extend(owner.to_le_bytes());
        }
        told.extend(lines.as_bytes());
        let owners = Owners::parse(&told).unwrap();
        // A page that nothing is told of counts too.
        let counts = owners.count(&BTreeSet::from([0, 1, 2, 3, 4, 5, 7, 9, 10, 11, 12]));
        let one = |class, region| ((class, region), 1);
        assert_eq!(
            counts,
            BTreeMap::from([
                one(Class::Unknown, "free"),
                one(Class::Unknown, "not a page the guest's kernel tells of"),
                one(Class::Kernel, "slab"),
                one(Class::Target, "sanitizer's shadow"),
                one(Class::Target, "program's file"),
                one(Class::Target, "program's .bss"),
                one(Class::Target, "heap"),
                one(Class::Target, "heap (sanitizer's)"),
                one(Class::Target, "anonymous mapping"),
                ((Class::Other, "a shell: file ld musl.so"), 2),
            ])
        );
        assert_eq!(owners.had(Class::Target), 8);
        told[8] = 11; // no such line
        assert!(Owners::parse(&told).is_none());
    }
}
