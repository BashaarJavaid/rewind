//! Step A: what a mark and a rewind do to memory, on a region of the host
//! module mapped here, with no KVM: freeze, dirty, list, release, compare.

use std::time::Instant;

use sha2::{Digest, Sha256};
use virtax_host_module::{Control, Memory, MemoryLayerName, MemoryName, PAGE};
use virtax_machine::Bytes;

const PAGE_SIZE: usize = PAGE as usize;

pub fn run(mib: u64) {
    let size = usize::try_from(mib << 20).expect("a size");
    let run = std::process::id();
    let layer =
        |name: &str| MemoryLayerName::try_from(format!("rewind-{run}-{name}")).expect("a name");
    let control = Control::open().expect("the host module is loaded");
    let region = control
        .create(Bytes(size as u64), &[], &layer("below"))
        .expect("the module answers")
        .expect("a region");
    let name = MemoryName::try_from(format!("rewind-{run}")).expect("a name");
    control
        .map(&region.name, &name, Bytes(0))
        .expect("the module answers")
        .expect("it is mapped");
    let memory = Memory::take(&name)
        .expect("the module answers")
        .expect("the memory");
    // SAFETY: a new shared mapping of the module's file, checked below.
    let at = unsafe {
        use std::os::fd::AsRawFd;
        libc::mmap(
            std::ptr::null_mut(),
            size,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_SHARED,
            memory.file().as_raw_fd(),
            0,
        )
    };
    assert_ne!(at, libc::MAP_FAILED, "{}", std::io::Error::last_os_error());
    // SAFETY: the mapping is `size` bytes long, and this is the one use of it.
    let bytes = unsafe { std::slice::from_raw_parts_mut(at.cast::<u8>(), size) };
    for (page, bytes) in bytes.chunks_mut(PAGE_SIZE).enumerate() {
        bytes.fill(page as u8 ^ 0x5a);
        bytes[..8].copy_from_slice(&page.to_le_bytes());
    }

    let own = layer("own");
    control
        .freeze(&region.name, &own)
        .expect("the module answers")
        .expect("it is frozen");
    let frozen = Sha256::digest(&*bytes);
    println!("a region of {mib} MiB, frozen; times are ns a page, medians of 21 rounds");
    println!(
        "{:>7} {:>6} {:>7} {:>9} {:>9} {:>9} {:>9}  hash",
        "pages", "stride", "runs", "holds", "release", "rewrite", "present"
    );
    for pages in [100usize, 1_000, 10_000] {
        for stride in [1usize, 3] {
            let mut times: [Vec<u64>; 4] = Default::default();
            let (mut runs, mut whole) = (0, true);
            let write = |bytes: &mut [u8], value: u8| {
                let began = Instant::now();
                for page in 0..pages {
                    // SAFETY: the byte is in the slice; volatile so that every write is made.
                    unsafe {
                        (&raw mut bytes[page * stride * PAGE_SIZE + 9]).write_volatile(value)
                    };
                }
                began.elapsed().as_nanos() as u64 / pages as u64
            };
            write(bytes, 1);
            for round in 0..21u8 {
                times[3].push(write(bytes, round));
                let began = Instant::now();
                let held = control
                    .holds(&own)
                    .expect("the module answers")
                    .expect("the layer");
                times[0].push(began.elapsed().as_nanos() as u64 / pages as u64);
                runs = held.len();
                assert_eq!(
                    held.iter().map(|run| run.size.0 / PAGE).sum::<u64>(),
                    pages as u64
                );
                let began = Instant::now();
                for run in &held {
                    let count = run.size.0 / PAGE;
                    assert_eq!(
                        memory.release(run.from.0 / PAGE, count).expect("released"),
                        count
                    );
                }
                times[1].push(began.elapsed().as_nanos() as u64 / pages as u64);
                if round % 10 == 0 {
                    whole &= Sha256::digest(&*bytes) == frozen;
                }
                times[2].push(write(bytes, round));
            }
            // The control: with the pages of the last round still written, the hash must differ.
            let seen = Sha256::digest(&*bytes) != frozen;
            for run in control
                .holds(&own)
                .expect("the module answers")
                .expect("the layer")
            {
                memory
                    .release(run.from.0 / PAGE, run.size.0 / PAGE)
                    .expect("released");
            }
            whole &= Sha256::digest(&*bytes) == frozen;
            let [holds, release, rewrite, present] = times.map(|mut times| {
                times.sort_unstable();
                times[times.len() / 2]
            });
            println!(
                "{pages:>7} {stride:>6} {runs:>7} {holds:>9} {release:>9} {rewrite:>9} {present:>9}  {}, unreleased {}",
                if whole { "equal" } else { "DIFFERS" },
                if seen { "differs" } else { "EQUAL" },
            );
            assert!(whole && seen);
        }
    }
    // SAFETY: the mapping is not used after this.
    unsafe { libc::munmap(at, size) };
    drop(memory);
    control
        .remove(&region.name)
        .expect("the module answers")
        .expect("it is removed");
    control
        .forget(&layer("below"))
        .expect("the module answers")
        .expect("it is forgotten");
}
