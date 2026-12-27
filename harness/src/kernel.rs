//! What the guest's kernel reports of itself: a memory error (KASAN), an oops, a warning.

use std::fs::{File, OpenOptions};
use std::io::{self, ErrorKind, Read, Seek, SeekFrom};
use std::os::unix::fs::OpenOptionsExt;

const O_NONBLOCK: i32 = 0o4000;
/// How a report's first line is told from the kernel's other lines.
const BEGINS: [&str; 8] = [
    "BUG: ",
    "WARNING: ",
    "UBSAN: ",
    "Oops: ",
    "Oops - ",
    "general protection fault",
    "kernel BUG at ",
    "Kernel panic",
];
/// How many functions of a module a key names.
const NAMED: usize = 3;

/// The kernel's log from the moment it was opened (docs.kernel.org/admin-guide/abi-testing, dev-kmsg).
pub struct Log(File);

impl Log {
    /// One that `waits` is for [`Log::wait`], another for [`Log::report`].
    pub fn open(waits: bool) -> io::Result<Self> {
        let mut file = OpenOptions::new()
            .read(true)
            .custom_flags(if waits { 0 } else { O_NONBLOCK })
            .open("/dev/kmsg")?;
        file.seek(SeekFrom::End(0))?;
        Ok(Self(file))
    }

    /// The next line; `None` when there is none now.
    fn line(&mut self) -> Option<String> {
        let mut record = [0; 8192];
        loop {
            match self.0.read(&mut record) {
                // One record a read: "priority,number,time,flags;text", a new line, then more about it.
                Ok(length) => {
                    let record = String::from_utf8_lossy(&record[..length]);
                    let text = record.split_once(';').map_or("", |(_, text)| text);
                    return Some(text.lines().next().unwrap_or("").to_owned());
                }
                // Lines were lost: go on with those that are left.
                Err(error) if error.kind() == ErrorKind::BrokenPipe => {}
                Err(_) => return None,
            }
        }
    }

    /// Waits until a report begins.
    pub fn wait(&mut self) {
        while self.line().is_some_and(|line| !begins(&line)) {}
    }

    /// The report among the lines since last asked, if there is one: its key, then its lines.
    pub fn report(&mut self) -> Option<String> {
        // Almost always there is nothing.
        let first = self.line()?;
        let mut lines = vec![first];
        lines.extend(std::iter::from_fn(|| self.line()));
        report(&lines)
    }
}

fn begins(line: &str) -> bool {
    BEGINS.iter().any(|begins| line.starts_with(begins))
}

/// A function's name in `word`, "name+0x12/0x34", without the number that Zig's C puts at the end of a name.
fn function(word: &str) -> Option<&str> {
    let (name, _) = word.split_once("+0x")?;
    Some(match name.rsplit_once("__") {
        Some((plain, number)) if number.bytes().all(|byte| byte.is_ascii_digit()) => plain,
        _ => name,
    })
}

/// The key of the first report among `lines`, then the lines from there on. The key has the report's first line without
/// addresses, process numbers and names, then the innermost functions of a module. Where in the first function it was
/// stays in the key: the module's calls are all built into one, virtax_control_ioctl, and one build has it at one place.
fn report(lines: &[String]) -> Option<String> {
    let first = lines.iter().position(|line| begins(line))?;
    let lines = &lines[first..];
    let mut words = Vec::new();
    let mut all = lines[0].split(' ');
    while let Some(word) = all.next() {
        match word {
            "CPU:" | "PID:" | "pfn:" | "process" => {
                all.next();
            }
            "address:" | "address" => break,
            _ if word.starts_with('[') || word.starts_with("CPU#") => {}
            _ => match function(word) {
                Some(_) => words.push(word.split('/').next().unwrap_or(word)),
                None if word.contains("0x") => {}
                None => words.push(word),
            },
        }
    }
    let mut key = words.join(" ");
    let mut named = 0;
    // The first stack is of what went wrong; the ones after it are of who allocated and freed.
    let mut stack = false;
    for line in &lines[1..] {
        let line = line.trim();
        if stack && (line == "</TASK>" || line.is_empty()) || named == NAMED {
            break;
        }
        stack |= line == "Call Trace:";
        let place = line.strip_prefix("RIP: 0010:").unwrap_or(line);
        let Some(name) = function(place).filter(|name| !name.contains(' ')) else {
            continue;
        };
        if place.ends_with(']') && !place.starts_with('?') && (named != 0 || !key.contains(name)) {
            key.push_str(if named == 0 { " in " } else { " < " });
            key.push_str(name);
            named += 1;
        }
    }
    Some(format!("{key}\n{}", lines.join("\n")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(text: &str) -> Option<String> {
        let lines: Vec<_> = text.lines().map(str::to_owned).collect();
        Some(report(&lines)?.lines().next()?.to_owned())
    }

    #[test]
    fn a_key_has_no_address_and_no_process() {
        let report = |address: &str, process: &str| {
            format!(
                "virtax_host: loading\n\
                 ==================================================================\n\
                 BUG: KASAN: slab-use-after-free in virtax_layer_find__4031+0x5d/0x90 [virtax_host]\n\
                 Read of size 8 at addr {address} by task module/{process}\n\
                 \n\
                 CPU: 0 UID: 0 PID: {process} Comm: module Tainted: G           O\n\
                 Call Trace:\n <TASK>\n dump_stack_lvl+0x53/0x70\n print_report+0xd0/0x640\n\
                 ? __pfx_x+0x10/0x10 [virtax_host]\n\
                 virtax_layer_find__4031+0x5d/0x90 [virtax_host]\n\
                 virtax_control_ioctl+0x12/0x90 [virtax_host]\n\
                 virtax_control_unlocked_ioctl+0x5c/0x130 [virtax_host]\n\
                 __x64_sys_ioctl+0x134/0x1b0\n </TASK>\n\n\
                 Freed by task {process}:\n kvfree+0x1/0x2\n virtax_free+0x1/0x2 [virtax_host]"
            )
        };
        let one = key(&report("ffff88800a1b2c40", "71"));
        assert_eq!(one, key(&report("ffff888012345678", "913")));
        assert_eq!(
            one.unwrap(),
            "BUG: KASAN: slab-use-after-free in virtax_layer_find__4031+0x5d in virtax_control_ioctl < virtax_control_unlocked_ioctl"
        );
    }

    #[test]
    fn a_warning_and_an_oops_have_keys_and_other_lines_have_none() {
        assert_eq!(
            key("WARNING: CPU: 0 PID: 88 at mm/x.c:12 some_function+0x1/0x2\nCall Trace:\n virtax_new+0x5/0x9 [virtax_host]").unwrap(),
            "WARNING: at mm/x.c:12 some_function+0x1 in virtax_new"
        );
        assert_eq!(
            key("BUG: unable to handle page fault for address: ffffc90000a81000\nRIP: 0010:virtax_x+0x5/0x9 [virtax_host]").unwrap(),
            "BUG: unable to handle page fault for in virtax_x"
        );
        assert_eq!(
            key("virtax_host: writing 3 pages failed\nCall Trace:\n x+0x1/0x2 [y]"),
            None
        );
    }
}
