//! For the dirty-page view (view/), and only with HARNESS_PAGES in the
//! environment: whose every page of the machine's memory is just before READY.
//! The mark comes after that, so a page is told here as whose it was then: what
//! becomes of a page that was free, only the run knows.
//!
//! The answer lies in the huge page: how many frames there are, in 8 bytes; for
//! each frame, in 2, the number of its owner's line; then the lines. A line is
//! CLASS, a tab, and what the kernel says of the page; for a process's page the
//! process's id, name and line of /proc/PID/maps, with tabs between them.

use std::ffi::c_ulong;
use std::fs::{self, File};
use std::io::{self, Cursor, Error, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::FileExt;

use crate::c;

pub const ROOM: usize = 1536 << 10;

/// Bits of /proc/kpageflags (include/uapi/linux/kernel-page-flags.h; reserved:
/// include/linux/kernel-page-flags.h), the first that is set tells, and lines
/// for them. BUDDY is on every page of a free block (fs/proc/page.c, mm/util.c,
/// set_ps_flags), whatever pagemap.rst says.
/// Reserved are above all the page structs and the per-CPU data.
const KINDS: [(u32, &str); 7] = [
    (10, "unknown\tfree at the mark"),
    (26, "kernel\tpage tables"),
    (7, "kernel\tslab: small objects"),
    (32, "kernel\treserved at boot"),
    (12, "other\tanonymous, no process found that maps it"),
    (5, "cache\tpage cache, not mapped"),
    (17, "other\ta huge page, no process found that maps it"),
];
/// The kernel's own allocations that are not slab, such as its stacks, and pages just freed, which are not in a free
/// block yet: the two look the same.
const NO_KIND: &str = "unknown\tno mark on it";

/// struct pm_scan_arg and PAGEMAP_SCAN (include/uapi/linux/fs.h). The scan steps over what is not mapped, which of a
/// sanitizer's shadow is terabytes.
#[repr(C)]
#[derive(Default)]
struct Scan {
    size: u64,
    flags: u64,
    start: u64,
    end: u64,
    walk_end: u64,
    vec: u64,
    vec_len: u64,
    max_pages: u64,
    category_inverted: u64,
    category_mask: u64,
    category_anyof_mask: u64,
    return_mask: u64,
}
const PAGEMAP_SCAN: c_ulong = 0xc060_6610;
const PRESENT: u64 = 1 << 3;

/// Calls `each` with the frame behind every page of `start` to `end` that is there.
fn frames(pagemap: &File, start: u64, end: u64, mut each: impl FnMut(u64)) -> io::Result<()> {
    let mut found = [[0u64; 3]; 64];
    let mut entries = [0u8; 4096];
    let mut from = start;
    while from < end {
        let mut scan = Scan {
            size: size_of::<Scan>() as u64,
            start: from,
            end,
            vec: (&raw mut found).addr() as u64,
            vec_len: found.len() as u64,
            category_mask: PRESENT,
            return_mask: PRESENT,
            ..Default::default()
        };
        // SAFETY: the structure and the places it names live through the call.
        let count = unsafe { c::ioctl(pagemap.as_raw_fd(), PAGEMAP_SCAN, &raw mut scan) };
        let count = usize::try_from(count).map_err(|_| Error::last_os_error())?;
        for [start, end, _] in &found[..count] {
            let (mut page, last) = (start / 4096, end / 4096);
            while page < last {
                let some = ((last - page) as usize).min(512);
                pagemap.read_exact_at(&mut entries[..some * 8], page * 8)?;
                for entry in entries[..some * 8].as_chunks().0 {
                    let entry = u64::from_le_bytes(*entry);
                    if entry >> 63 != 0 {
                        each(entry & ((1 << 55) - 1));
                    }
                }
                page += some as u64;
            }
        }
        from = scan.walk_end;
    }
    Ok(())
}

/// What is told is written where it stays, not to a buffer first: the pages of
/// one given back afterwards would be told as the target's.
struct Pages<'a> {
    owners: &'a mut [u8],
    lines: Cursor<&'a mut [u8]>,
    count: u16,
}

impl Pages<'_> {
    fn line(&mut self, line: std::fmt::Arguments) -> io::Result<u16> {
        writeln!(self.lines, "{line}")?;
        self.count += 1;
        Ok(self.count - 1)
    }

    fn own(&mut self, frame: u64, line: u16) {
        if let Some(owner) = self.owners.as_chunks_mut().0.get_mut(frame as usize) {
            *owner = line.to_le_bytes();
        }
    }

    fn process(&mut self, class: &str, id: u32) -> io::Result<()> {
        let of = format!("/proc/{id}");
        let name = fs::read_to_string(format!("{of}/comm"))?;
        let name = name.trim_end().replace(char::is_control, "?");
        let maps = fs::read_to_string(format!("{of}/maps"))?;
        let pagemap = File::open(format!("{of}/pagemap"))?;
        for map in maps.lines() {
            let range = map
                .split(' ')
                .next()
                .and_then(|range| range.split_once('-'));
            let Some((Ok(start), Ok(end))) = range
                .map(|(start, end)| (u64::from_str_radix(start, 16), u64::from_str_radix(end, 16)))
            else {
                return Err(Error::other(format!("not a mapping: {map}")));
            };
            // The vsyscall page is the kernel's address, not the process's.
            if start >> 63 != 0 {
                continue;
            }
            let line = self.line(format_args!("{class}\t{id}\t{name}\t{map}"))?;
            frames(&pagemap, start, end, |frame| self.own(frame, line))?;
        }
        Ok(())
    }
}

/// Writes it to `room`; the huge page is at `block`. How long it is.
pub fn tell(room: &mut [u8], block: u64) -> io::Result<usize> {
    let flags = File::open("/proc/kpageflags")?;
    let mut entries = [0; 4096];
    let mut count = 0;
    // The file tells no size: its end is where a read gives nothing.
    loop {
        let read = flags.read_at(&mut entries, count as u64 * 8)? / 8;
        if read == 0 {
            break;
        }
        let owners = room
            .get_mut(8 + count * 2..8 + (count + read) * 2)
            .ok_or_else(|| Error::other("the machine has too many pages for the view"))?;
        for (owner, entry) in owners
            .as_chunks_mut()
            .0
            .iter_mut()
            .zip(entries.as_chunks().0)
        {
            let entry = u64::from_le_bytes(*entry);
            let kind = KINDS.iter().position(|(bit, _)| entry >> bit & 1 != 0);
            let kind = kind.unwrap_or(KINDS.len()) as u16;
            *owner = kind.to_le_bytes();
        }
        count += read;
    }
    let (head, text) = room.split_at_mut(8 + count * 2);
    let (head, owners) = head.split_at_mut(8);
    head.copy_from_slice(&(count as u64).to_le_bytes());
    let mut pages = Pages {
        owners,
        lines: Cursor::new(text),
        count: 0,
    };
    for (_, kind) in KINDS {
        pages.line(format_args!("{kind}"))?;
    }
    pages.line(format_args!("{NO_KIND}"))?;

    for part in fs::read_to_string("/proc/iomem")?.lines() {
        if let Some((range, name)) = part.trim().split_once(" : Kernel ")
            && let Some((from, to)) = range.split_once('-')
            && let (Ok(from), Ok(to)) = (u64::from_str_radix(from, 16), u64::from_str_radix(to, 16))
        {
            let line = pages.line(format_args!("kernel\tits image: {name}"))?;
            (from / 4096..=to / 4096).for_each(|frame| pages.own(frame, line));
        }
    }

    // Of a page that more than one maps, the last here is told: the target's process, which is this one.
    let (target, harness) = (std::process::id(), std::os::unix::process::parent_id());
    let mut others: Vec<u32> = fs::read_dir("/proc")?
        .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse().ok())
        .filter(|id| *id != target && *id != harness)
        .collect();
    others.sort_unstable();
    for id in others {
        // One may end meanwhile.
        let _ = pages.process("other", id);
    }
    pages.process("harness", harness)?;
    pages.process("target", target)?;
    let line = pages.line(format_args!("harness\tinput, coverage map"))?;
    (block / 4096..(block + (2 << 20)) / 4096).for_each(|frame| pages.own(frame, line));
    Ok(8 + count * 2 + pages.lines.position() as usize)
}
