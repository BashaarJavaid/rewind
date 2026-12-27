//! The harness on the Virtax host module, under kernel coverage: an input is a sequence of calls of its control, memory
//! and storage devices. The devices are root's alone (mode 0600), so what it finds is a matter of robustness.
//!
//! The grammar:
//! 1. An input is operations one after the other, 64 at most; what an input is short of reads as zeroes.
//! 2. An operation is a byte that picks it out of `OPERATIONS`, then a byte `how`, then its arguments, a byte each.
//! 3. A byte that picks a thing (a layer, a region, a memory, an open file) picks among those that this operation can
//!    work on now, as the module itself described them in its answers.
//! 4. An operation with nothing to work on is a `create` instead.
//! 5. A size, a place or a count is a few pages, and lies within the thing it is of.
//! 6. With `how` from 0xf0 on, one input byte in sixteen, the operation's number is one of `BOUNDS` instead, right or not,
//!    and it picks among all things, fit or not. Every other operation is one the module should take.
//! 7. A buffer is the harness's own, or with `how` odd a mapping of the module's own memory.
//! 8. Files are relative to where the harness was started (targets/module/start), all of it in memory.
//! 9. After the last operation everything is closed, removed and forgotten, under coverage too.
//! 10. `calls` and `accepted` of the block count the operations and those the module took.

mod abi;
mod world;

use std::fs::OpenOptions;
use std::os::unix::fs::FileExt;

fn main() -> std::io::Result<()> {
    harness::run(true, || {
        let control = OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/virtax-control")?;
        // A layer's file: data, a hole, data, and an end inside a page.
        let base = std::fs::File::create("base")?;
        base.write_all_at(&[0x5a; 9 * 4096], 0)?;
        base.write_all_at(&[0xa5; 5000], 70 * 4096)?;
        // Where memory is put away.
        std::fs::write("away", vec![0; 1024 * 4096])?;
        let kcov = harness::kcov::Kcov::start("virtax_host")?;
        let mut world = world::World::new(control, kcov);
        Ok(move |input: &[u8]| world.play(input))
    })
}
