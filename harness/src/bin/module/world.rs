//! What an input has made in the module so far, and the operations on it.

use std::ffi::{c_int, c_long, c_void};
use std::fs::{File, OpenOptions};
use std::os::fd::AsRawFd;
use std::os::unix::fs::FileExt;

use crate::abi::*;
use harness::kcov::Kcov;

const MOST_OPERATIONS: usize = 64;
const MOST_REGIONS: usize = 8;
const MOST_FILES: usize = 4;
const LAYERS: usize = 96;
const MEMORIES: usize = 3;
/// Pages of the harness's own buffer: more than a region has.
const BUFFER: usize = 160;
const RUNS: usize = 128;
const BOUNDS: [u64; 16] = [
    0,
    1,
    PAGE - 1,
    PAGE,
    PAGE + 1,
    63 * PAGE,
    64 * PAGE,
    65 * PAGE,
    1 << 20,
    0x7fff_ffff,
    0x8000_0000,
    0xffff_ffff,
    0xffff_f000,
    1 << 32,
    (1 << 32) + PAGE,
    (1 << 32) - PAGE,
];

type Operation = fn(&mut World, &mut Input) -> Option<bool>;

/// What the first byte picks from; the ones listed twice or more come as much more often.
const OPERATIONS: [Operation; 41] = [
    World::create,
    World::create,
    World::create,
    World::receive,
    World::import,
    World::map,
    World::map,
    World::map,
    World::take,
    World::take,
    World::take,
    World::touch,
    World::touch,
    World::touch,
    World::touch,
    World::write,
    World::write,
    World::write,
    World::freeze,
    World::freeze,
    World::freeze,
    World::freeze,
    World::release,
    World::release,
    World::merge,
    World::merge,
    World::remove,
    World::forget,
    World::forget,
    World::read,
    World::read,
    World::written,
    World::written,
    World::holds,
    World::put_away,
    World::told,
    World::open_storage,
    World::open_storage,
    World::use_storage,
    World::use_storage,
    World::seal_or_close,
];

unsafe extern "C" {
    fn mmap(
        at: *mut c_void,
        size: usize,
        prot: c_int,
        flags: c_int,
        fd: c_int,
        offset: c_long,
    ) -> *mut c_void;
    fn munmap(at: *mut c_void, size: usize) -> c_int;
    fn madvise(at: *mut c_void, size: usize, advice: c_int) -> c_int;
}
const POPULATE_READ: c_int = 22;
const POPULATE_WRITE: c_int = 23;

struct Input<'a> {
    left: &'a [u8],
    how: u8,
}

impl Input<'_> {
    fn byte(&mut self) -> u8 {
        let Some((first, left)) = self.left.split_first() else {
            return 0;
        };
        self.left = left;
        *first
    }

    fn below(&mut self, count: usize) -> usize {
        usize::from(self.byte()) % count
    }

    fn wild(&self) -> bool {
        self.how >= 0xf0
    }

    /// One of the places in 0..`count` that `fits`, or any of them when the operation is wild.
    fn pick(&mut self, count: usize, fits: impl Fn(usize) -> bool) -> Option<usize> {
        let fit: Vec<usize> = (0..count).filter(|at| self.wild() || fits(*at)).collect();
        if fit.is_empty() {
            return None;
        }
        Some(fit[self.below(fit.len())])
    }

    /// A number of bytes: `pages` of them, or one of the bounds when the operation is wild.
    fn bytes(&self, pages: usize) -> u64 {
        if self.wild() {
            BOUNDS[usize::from(self.how & 15)]
        } else {
            pages as u64 * PAGE
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    None,
    Own,
    /// Whole, and from a file or not.
    File,
    Whole,
    /// Frozen here: the only kind that is exported.
    Shared,
    /// Being received, and whether a file fills it now.
    Partial(bool),
}

struct Region {
    name: Name,
    pages: usize,
    /// Layers by their places in `World::layers`, the lowest first, its own last.
    chain: Vec<usize>,
    memory: Option<(usize, usize)>,
}

struct Taken {
    file: File,
    memory: usize,
    open: bool,
    at: *mut u8,
    pages: usize,
}

struct Stored {
    file: File,
    layer: usize,
    incoming: bool,
    finished: bool,
}

pub struct World {
    control: File,
    kcov: Kcov,
    layers: [Kind; LAYERS],
    regions: Vec<Region>,
    taken: Vec<Taken>,
    stored: Vec<Stored>,
    away: bool,
    buffer: Vec<u8>,
    runs: Vec<[u64; 2]>,
}

fn layer(at: usize) -> Name {
    name(&format!("layer-{at}"))
}

fn memory(at: usize) -> Name {
    name(&format!("memory-{at}"))
}

fn name<const SIZE: usize>(text: &str) -> [u8; SIZE] {
    let mut name = [0; SIZE];
    name[..text.len()].copy_from_slice(text.as_bytes());
    name
}

fn device(name: &str) -> Option<File> {
    OpenOptions::new().read(true).write(true).open(name).ok()
}

impl World {
    pub fn new(control: File, kcov: Kcov) -> Self {
        // Every third page is zeroes, the others are each their own.
        let buffer = (0..BUFFER * PAGE as usize)
            .map(|at| at / PAGE as usize)
            .map(|page| if page % 3 == 0 { 0 } else { page as u8 })
            .collect();
        Self {
            control,
            kcov,
            layers: [Kind::None; LAYERS],
            regions: Vec::new(),
            taken: Vec::new(),
            stored: Vec::new(),
            away: false,
            buffer,
            runs: vec![[0; 2]; RUNS],
        }
    }

    pub fn play(&mut self, input: &[u8]) {
        let mut input = Input {
            left: input,
            how: 0,
        };
        for _ in 0..MOST_OPERATIONS {
            if input.left.is_empty() {
                break;
            }
            let operation = OPERATIONS[input.below(OPERATIONS.len())];
            input.how = input.byte();
            let took = match operation(self, &mut input) {
                Some(took) => Some(took),
                None => {
                    input.how = 0;
                    self.create(&mut input).or_else(|| self.told(&mut input))
                }
            };
            harness::called(took == Some(true));
        }
        self.end();
    }

    fn call<T: Argument>(&self, device: &File, argument: &mut T) -> bool {
        self.kcov.trace(|| argument.call(device))
    }

    fn free_layer(&self) -> Option<usize> {
        self.layers.iter().position(|kind| *kind == Kind::None)
    }

    fn is_under(&self, layer: usize) -> bool {
        self.regions
            .iter()
            .any(|region| region.chain.contains(&layer))
    }

    /// The taken memory's pages that a region lies at.
    fn is_there(&self, memory: usize, page: usize) -> bool {
        self.regions.iter().any(|region| {
            region
                .memory
                .is_some_and(|(of, at)| of == memory && (at..at + region.pages).contains(&page))
        })
    }

    /// A place for `pages` pages that the module copies from or to, and how many bytes there are. No length we pass may be
    /// more than that: a wild one once was, longer than our own buffer, and our heap was written over.
    fn place(&self, input: &Input, pages: usize) -> (u64, u64) {
        if input.how & 1 == 1
            && let Some(taken) = self.taken.iter().find(|taken| {
                taken.pages >= pages && (0..pages).all(|page| self.is_there(taken.memory, page))
            })
        {
            return (taken.at.addr() as u64, taken.pages as u64 * PAGE);
        }
        let buffer = self.buffer.as_ptr().expose_provenance() as u64;
        (buffer, self.buffer.len() as u64)
    }

    /// Takes in what the module says a region is now.
    fn described(&mut self, region: &crate::abi::Region) -> (Name, Vec<usize>) {
        let chain = region.chain[..region.depth as usize]
            .iter()
            .filter_map(|told| {
                let at = (0..LAYERS).find(|at| layer(*at) == told.name)?;
                match (told.is, self.layers[at]) {
                    (2, _) => self.layers[at] = Kind::Own,
                    (1, _) => self.layers[at] = Kind::Shared,
                    _ => {}
                }
                Some(at)
            })
            .collect();
        (region.name, chain)
    }

    fn create(&mut self, input: &mut Input) -> Option<bool> {
        if self.regions.len() == MOST_REGIONS {
            return None;
        }
        let own = self.free_layer()?;
        let mut argument = Create::new();
        let pages = 1 + input.below(BUFFER - 1);
        argument.size = input.bytes(pages);
        argument.own = layer(own);
        for depth in 0..input.below(4) {
            let fits = |at| matches!(self.layers[at], Kind::File | Kind::Whole | Kind::Shared);
            let Some(over) = input.pick(LAYERS, fits) else {
                break;
            };
            argument.over[depth] = layer(over);
            argument.depth += 1;
        }
        let took = self.call(&self.control, &mut *argument);
        if took {
            let (name, chain) = self.described(&argument.region);
            self.regions.push(Region {
                name,
                pages: (argument.size / PAGE) as usize,
                chain,
                memory: None,
            });
        }
        Some(took)
    }

    fn receive(&mut self, input: &mut Input) -> Option<bool> {
        let new = self.free_layer()?;
        let mut argument = Receive::new();
        argument.layer = layer(new);
        let pages = 1 + input.below(BUFFER - 1);
        argument.size = input.bytes(pages);
        let took = self.call(&self.control, &mut *argument);
        if took {
            self.layers[new] = Kind::Partial(false);
        }
        Some(took)
    }

    fn import(&mut self, _: &mut Input) -> Option<bool> {
        let new = self.free_layer()?;
        let mut argument = Import::new();
        argument.layer = layer(new);
        argument.from = name("base");
        let took = self.call(&self.control, &mut *argument);
        if took {
            self.layers[new] = Kind::File;
        }
        Some(took)
    }

    fn map(&mut self, input: &mut Input) -> Option<bool> {
        let region = input.pick(self.regions.len(), |at| self.regions[at].memory.is_none())?;
        let into = input.below(MEMORIES);
        let end = self
            .regions
            .iter()
            .filter_map(|region| region.memory.map(|(of, at)| (of, at + region.pages)))
            .filter_map(|(of, end)| (of == into).then_some(end))
            .max()
            .unwrap_or(0);
        let mut argument = Map::new();
        argument.region = self.regions[region].name;
        argument.into = memory(into);
        // Next to what is there, or a few pages on.
        argument.at = input.bytes(end + input.left.first().map_or(0, |gap| usize::from(gap % 4)));
        input.byte();
        let took = self.call(&self.control, &mut *argument);
        if took {
            self.regions[region].memory = Some((into, (argument.at / PAGE) as usize));
        }
        Some(took)
    }

    fn take(&mut self, input: &mut Input) -> Option<bool> {
        if self.taken.len() == MOST_FILES {
            return None;
        }
        let there = |at| {
            self.regions
                .iter()
                .any(|region| region.memory.is_some_and(|(of, _)| of == at))
        };
        let of = input.pick(MEMORIES, there)?;
        let file = device("/dev/virtax-memory")?;
        let mut argument = Take::new();
        argument.memory = memory(of);
        argument.mode = u32::from(input.how & 6 == 0);
        let took = self.call(&file, &mut *argument);
        if took {
            let pages = (argument.size / PAGE).min(4 * BUFFER as u64) as usize;
            // SAFETY: a new mapping, placed by the kernel; PROT_READ | PROT_WRITE, MAP_SHARED.
            let at = unsafe {
                mmap(
                    std::ptr::null_mut(),
                    pages * PAGE as usize,
                    3,
                    1,
                    file.as_raw_fd(),
                    0,
                )
            };
            let at = if at.addr() == usize::MAX {
                std::ptr::null_mut()
            } else {
                at.cast()
            };
            self.taken.push(Taken {
                file,
                memory: of,
                open: argument.mode == 1,
                at,
                pages: if at.is_null() { 0 } else { pages },
            });
        }
        Some(took)
    }

    /// Reads or writes a few pages through a mapping, as a machine does.
    fn touch(&mut self, input: &mut Input) -> Option<bool> {
        let taken = input.pick(self.taken.len(), |at| self.taken[at].pages != 0)?;
        let (of, pages, at) = (
            self.taken[taken].memory,
            self.taken[taken].pages,
            self.taken[taken].at,
        );
        let first = input.pick(pages, |page| self.is_there(of, page))?;
        let many = (1 + input.below(8)).min(pages - first);
        let many = (first..first + many)
            .take_while(|page| input.wild() || self.is_there(of, *page))
            .count();
        let write = input.how & 1 == 0;
        let took = self.kcov.trace(|| {
            // SAFETY: the pages lie in the mapping. A page that no region has fails the advice, and is then left alone:
            // reading it would end this process.
            unsafe {
                let at = at.add(first * PAGE as usize);
                let advice = if write { POPULATE_WRITE } else { POPULATE_READ };
                let took = madvise(at.cast(), many * PAGE as usize, advice) == 0;
                if took && write {
                    for page in 0..many {
                        at.add(page * PAGE as usize).write_volatile(input.how);
                    }
                }
                took
            }
        });
        Some(took)
    }

    /// The first page and the number of pages of a few of `pages`.
    fn some(input: &mut Input, pages: usize) -> (usize, usize) {
        let first = input.below(pages.max(1));
        (
            first,
            1 + input.below(24).min(pages.saturating_sub(first + 1)),
        )
    }

    fn write(&mut self, input: &mut Input) -> Option<bool> {
        let sealed = |of| {
            self.taken
                .iter()
                .any(|taken| taken.memory == of && !taken.open)
        };
        let region = input.pick(self.regions.len(), |at| {
            !self.regions[at].memory.is_some_and(|(of, _)| sealed(of))
        })?;
        let region = &self.regions[region];
        let mut argument = Write::new();
        argument.region = region.name;
        let (first, many) = Self::some(input, region.pages);
        argument.from = first as u64 * PAGE;
        argument.size = input.bytes(many);
        // Zeroes, one time in four.
        if input.how & 6 != 0 {
            let (buffer, room) = self.place(input, many);
            argument.buffer = buffer;
            argument.size = argument.size.min(room);
        }
        Some(self.call(&self.control, &mut *argument))
    }

    fn read(&mut self, input: &mut Input) -> Option<bool> {
        let region = input.pick(self.regions.len(), |_| true)?;
        let region = &self.regions[region];
        let mut argument = Read::new();
        argument.region = region.name;
        let (first, many) = Self::some(input, region.pages);
        argument.from = first as u64 * PAGE;
        let (buffer, room) = self.place(input, many);
        argument.size = input.bytes(many).min(room);
        argument.buffer = buffer;
        argument.zeros = self.runs.as_ptr().expose_provenance() as u64;
        argument.capacity = RUNS as u64;
        Some(self.call(&self.control, &mut *argument))
    }

    fn written(&mut self, input: &mut Input) -> Option<bool> {
        let region = input.pick(self.regions.len(), |_| true)?;
        let mut argument = Written::new();
        argument.region = self.regions[region].name;
        argument.from = input.bytes(0);
        argument.runs = self.runs.as_ptr().expose_provenance() as u64;
        argument.capacity = 1 + input.below(RUNS) as u64;
        Some(self.call(&self.control, &mut *argument))
    }

    fn holds(&mut self, input: &mut Input) -> Option<bool> {
        let of = input.pick(LAYERS, |at| self.layers[at] != Kind::None)?;
        let mut argument = Holds::new();
        argument.layer = layer(of);
        argument.runs = self.runs.as_ptr().expose_provenance() as u64;
        argument.capacity = if input.wild() {
            input.bytes(0).min(RUNS as u64)
        } else {
            RUNS as u64
        };
        Some(self.call(&self.control, &mut *argument))
    }

    fn freeze(&mut self, input: &mut Input) -> Option<bool> {
        let region = input.pick(self.regions.len(), |at| {
            self.regions[at].chain.len() < DEEPEST
        })?;
        let own = self.free_layer()?;
        let mut argument = Freeze::new();
        argument.region.name = self.regions[region].name;
        argument.own = layer(own);
        let took = self.call(&self.control, &mut *argument);
        if took {
            self.regions[region].chain = self.described(&argument.region).1;
        }
        Some(took)
    }

    fn merge(&mut self, input: &mut Input) -> Option<bool> {
        let whole = |at: usize| matches!(self.layers[at], Kind::Whole | Kind::Shared);
        let region = input.pick(self.regions.len(), |at| {
            self.regions[at].chain.iter().any(|at| whole(*at))
        })?;
        let below = &self.regions[region].chain[..self.regions[region].chain.len() - 1];
        let first = input.pick(below.len(), |at| whole(below[at]))?;
        let run = below[first..]
            .iter()
            .take_while(|at| input.wild() || whole(**at))
            .count();
        let count = 1 + input.below(run);
        let mut argument = Merge::new();
        for (name, at) in argument.layers.iter_mut().zip(&below[first..first + count]) {
            *name = layer(*at);
        }
        argument.count = count as u32;
        argument.into = layer(self.free_layer()?);
        argument.region.name = self.regions[region].name;
        let took = self.call(&self.control, &mut *argument);
        if took {
            self.regions[region].chain = self.described(&argument.region).1;
        }
        Some(took)
    }

    fn remove(&mut self, input: &mut Input) -> Option<bool> {
        let is_taken = |of| self.taken.iter().any(|taken| taken.memory == of);
        let at = input.pick(self.regions.len(), |at| {
            !self.regions[at].memory.is_some_and(|(of, _)| is_taken(of))
        })?;
        Some(self.remove_region(at))
    }

    fn remove_region(&mut self, at: usize) -> bool {
        let mut argument = Remove::new();
        argument.region = self.regions[at].name;
        let took = self.call(&self.control, &mut *argument);
        if took {
            let region = self.regions.remove(at);
            // Its own layer goes with it.
            if let Some(own) = region.chain.last() {
                self.layers[*own] = Kind::None;
            }
        }
        took
    }

    fn forget(&mut self, input: &mut Input) -> Option<bool> {
        let at = input.pick(LAYERS, |at| {
            self.layers[at] != Kind::None && !self.is_under(at)
        })?;
        Some(self.forget_layer(at))
    }

    fn forget_layer(&mut self, at: usize) -> bool {
        let mut argument = Forget::new();
        argument.layer = layer(at);
        let took = self.call(&self.control, &mut *argument);
        if took {
            self.layers[at] = Kind::None;
        }
        took
    }

    fn release(&mut self, input: &mut Input) -> Option<bool> {
        let taken = input.pick(self.taken.len(), |_| true)?;
        let taken = &self.taken[taken];
        let mut argument = Release::new();
        let (first, many) = Self::some(input, taken.pages);
        argument.first = first as u64;
        argument.count = if input.wild() {
            input.bytes(0) % 4096
        } else {
            many as u64
        };
        Some(self.call(&taken.file, &mut *argument))
    }

    /// Orders memory put away beyond some pages, or ends that.
    fn put_away(&mut self, input: &mut Input) -> Option<bool> {
        // The next byte of the input sets how many pages stay in memory.
        let keep = 24 + input.byte() as usize;
        Some(self.order_away((input.how & 3 != 3).then_some(keep as u64 * PAGE)))
    }

    fn order_away(&mut self, keep: Option<u64>) -> bool {
        let mut argument = PutAway::new();
        argument.keep = keep.unwrap_or(u64::MAX);
        if keep.is_some() {
            argument.into = name("away");
        }
        let took = self.call(&self.control, &mut *argument);
        if took {
            self.away = keep.is_some();
        }
        took
    }

    fn told(&mut self, input: &mut Input) -> Option<bool> {
        if input.how & 1 == 0 {
            return Some(self.call(&self.control, &mut *Held::new()));
        }
        // An entry is 5 u64 and three names and two u32: 232 bytes.
        let mut argument = Regions::new();
        argument.entries = self.buffer.as_ptr().expose_provenance() as u64;
        argument.capacity = input.below(MOST_REGIONS + 1) as u64;
        argument.from = input.below(3) as u64;
        Some(self.call(&self.control, &mut *argument))
    }

    /// Opens a layer to fill it or to read it out, or writes a frozen one to a file.
    fn open_storage(&mut self, input: &mut Input) -> Option<bool> {
        let of = input.pick(LAYERS, |at| {
            !matches!(
                self.layers[at],
                Kind::None | Kind::Own | Kind::Partial(true)
            )
        })?;
        if self.layers[of] == Kind::Shared && input.how & 1 == 0 {
            let mut argument = Export::new();
            argument.layer = layer(of);
            argument.to = name("out");
            return Some(self.call(&self.control, &mut *argument));
        }
        if self.stored.len() == MOST_FILES {
            return None;
        }
        let file = device("/dev/virtax-storage")?;
        let incoming = self.layers[of] == Kind::Partial(false);
        let took = if incoming {
            let mut argument = Incoming::new();
            argument.layer = layer(of);
            self.call(&file, &mut *argument)
        } else {
            let mut argument = Outgoing::new();
            argument.layer = layer(of);
            self.call(&file, &mut *argument)
        };
        if took {
            if incoming {
                self.layers[of] = Kind::Partial(true);
            }
            self.stored.push(Stored {
                file,
                layer: of,
                incoming,
                finished: false,
            });
        }
        Some(took)
    }

    /// Fills a layer some more or says that it is whole; or reads one out.
    fn use_storage(&mut self, input: &mut Input) -> Option<bool> {
        let at = input.pick(self.stored.len(), |at| !self.stored[at].finished)?;
        let stored = &self.stored[at];
        if !stored.incoming {
            let mut argument = Runs::new();
            argument.runs = self.runs.as_mut_ptr().expose_provenance() as u64;
            argument.capacity = RUNS as u64;
            let mut took = self.call(&stored.file, &mut *argument);
            if took && argument.count != 0 {
                let [from, size] = self.runs[0];
                let size = (size as usize).min(self.buffer.len());
                let into = &mut self.buffer[..size];
                took = self.kcov.trace(|| stored.file.read_at(into, from).is_ok());
            }
            return Some(took);
        }
        if input.how & 3 == 0 {
            let took = self.kcov.trace(|| plain(&stored.file, FINISH));
            if took {
                self.layers[stored.layer] = Kind::Whole;
                self.stored[at].finished = true;
            }
            return Some(took);
        }
        // Within the first pages, which every layer may be short of: then it is refused.
        let (first, many) = Self::some(input, 4);
        let bytes = &self.buffer[first * PAGE as usize..]
            [..many * PAGE as usize - usize::from(input.how & 4) * 100];
        let took = self
            .kcov
            .trace(|| stored.file.write_at(bytes, first as u64 * PAGE).is_ok());
        Some(took)
    }

    fn seal_or_close(&mut self, input: &mut Input) -> Option<bool> {
        if input.how & 1 == 0
            && let Some(at) = input.pick(self.taken.len(), |_| true)
        {
            if input.how & 2 == 0 {
                let taken = &mut self.taken[at];
                taken.open = false;
                return Some(self.kcov.trace(|| plain(&taken.file, SEAL)));
            }
            self.give(at);
            return Some(true);
        }
        let at = input.pick(self.stored.len(), |_| true)?;
        self.close(at);
        Some(true)
    }

    fn give(&mut self, at: usize) {
        let taken = self.taken.remove(at);
        self.kcov.trace(|| {
            // SAFETY: the mapping is this taken memory's, and goes with it.
            unsafe { munmap(taken.at.cast(), taken.pages * PAGE as usize) };
            drop(taken.file);
        });
    }

    fn close(&mut self, at: usize) {
        let stored = self.stored.remove(at);
        if self.layers[stored.layer] == Kind::Partial(true) && stored.incoming {
            self.layers[stored.layer] = Kind::Partial(false);
        }
        self.kcov.trace(|| drop(stored.file));
    }

    /// Takes everything out of the module again.
    fn end(&mut self) {
        while !self.stored.is_empty() {
            self.close(0);
        }
        while !self.taken.is_empty() {
            self.give(0);
        }
        while !self.regions.is_empty() && self.remove_region(0) {}
        for at in 0..LAYERS {
            if self.layers[at] != Kind::None {
                self.forget_layer(at);
            }
        }
        if self.away {
            // Off only once nothing is under way there.
            for _ in 0..20 {
                if self.order_away(None) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
        self.regions.clear();
        self.layers = [Kind::None; LAYERS];
        self.away = false;
    }
}
