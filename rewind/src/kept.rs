//! What pages that are copied back in place, and so stay in the machine's own
//! layer, mean for a refusal, a rewind that gives every page back, a second
//! mark, and a machine whose memory is taken as a fork or a capture takes it
//! or that is woken from its state. Run with a build for tests, which hashes
//! the machine before and after it refuses a rewind.

use sha2::{Digest, Sha256};
use virtax_host_module::{Control, MemoryLayerName, PAGE, Pages, RegionName, Under};
use virtax_machine::Bytes;
use virtax_vmm::*;

use crate::cycle::WARNINGS;
use crate::refusals::Told;
use crate::standalone::{Files, Standalone};
use crate::working;

/// A hash of all of a region's memory, as the worker reads it to save it.
fn memory(control: &Control, region: &RegionName, size: Bytes) -> Vec<u8> {
    const PART: u64 = 4096 * PAGE;
    let mut hash = Sha256::new();
    for from in (0..size.0).step_by(PART as usize) {
        let size = Bytes(PART.min(size.0 - from));
        // It leaves the pages that are all zeros as they were.
        let mut bytes = vec![0; size.0 as usize];
        let from = Bytes(from);
        control
            .read(region, Pages { from, size }, &mut bytes)
            .expect("the module answers")
            .expect("the region");
        hash.update(&bytes);
    }
    hash.finalize().to_vec()
}

struct Machine {
    machine: Standalone,
    mark: Vec<u8>,
}

impl Machine {
    /// Rewinds the machine `times` times: whether each was exact, or why not,
    /// and the last answer.
    async fn back(&mut self, times: u32, copy_back: bool) -> (String, RewindReply) {
        let mut last = RewindReply::default();
        for _ in 0..times {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            let request = RewindRequest {
                hash: true,
                copy_back,
                ..Default::default()
            };
            last = match self.machine.client.rewind(request).await {
                Ok(reply) => reply.into_inner(),
                Err(status) => return (status.message().to_owned(), last),
            };
            if !last.refused.is_empty() {
                return (last.refused.clone(), last);
            }
            if last.state_hash != self.mark {
                return ("MISMATCH".into(), last);
            }
        }
        ("exact".into(), last)
    }
}

/// Marks a machine that works, and has its rewinds keep pages.
async fn keeping(told: &mut Told, mut machine: Standalone) -> Machine {
    let mark = machine.client.mark(MarkRequest { hash: true }).await;
    let mark = mark.expect("it is marked").into_inner().state_hash;
    let mut machine = Machine { machine, mark };
    let (said, last) = machine.back(12, true).await;
    told.check("copied back 12 times", "exact", &said);
    let kept = format!("{} kept", last.kept_pages > 20);
    told.check(&format!("{} pages", last.kept_pages), "true kept", &kept);
    machine
}

pub async fn run(files: &Files) -> bool {
    let mut told = Told::default();
    let machine = Standalone::boot(files).await;
    machine.ready().await;
    working::begin(&machine).await;
    let before = machine.run("before", WARNINGS).await;
    let mut machine = keeping(&mut told, machine).await;

    let request = RewindRequest {
        hash: true,
        copy_back: true,
        coverage: Some(Range {
            at: 1 << 40,
            size: 4096,
        }),
        ..Default::default()
    };
    let refused = machine.machine.client.rewind(request).await;
    let refused = refused.expect("it answers").into_inner().refused;
    told.check("refused with pages kept", "(unchanged) the cov", &refused);
    let (said, _) = machine.back(3, true).await;
    told.check("(then)", "exact", &said);

    // Every page given back, the kept ones too, and what comes after that.
    let (said, last) = machine.back(1, false).await;
    told.check("every page given back", "exact", &said);
    let kept = last.kept_pages;
    let all = format!("{}", last.dirty_pages >= kept);
    told.check("(the kept ones too)", "true", &all);
    let (said, _) = machine.back(5, true).await;
    told.check("copied back again", "exact", &said);
    let again = machine.machine.client.mark(MarkRequest { hash: false });
    let again = again.await.map_or_else(
        |status| status.message().to_owned(),
        |_| "marked".to_owned(),
    );
    told.check("a second mark", "keeps that one", &again);

    // As a fork or a capture does: held, its memory frozen, and what was
    // written until then read through the layers, in a region of their own.
    let client = &mut machine.machine.client;
    let paused = client.pause(PauseRequest::default()).await;
    paused.expect("it is held");
    let (control, region) = machine.machine.memory();
    let whole = memory(control, &region.name, region.size);
    let name = |what: &str| {
        MemoryLayerName::try_from(format!("rewind-{}-{what}", std::process::id())).expect("a name")
    };
    let frozen = control
        .freeze(&region.name, &name("after"))
        .expect("the module answers")
        .expect("it is frozen");
    let under: Vec<_> = frozen
        .chain
        .under
        .iter()
        .map(|(Under::Provided(layer) | Under::Shared(layer))| layer.clone())
        .collect();
    let fork = control
        .create(region.size, &under, &name("fork"))
        .expect("the module answers")
        .expect("a region");
    let same = memory(control, &fork.name, fork.size) == whole;
    told.check("the memory of a fork", "true", &same.to_string());
    control
        .remove(&fork.name)
        .expect("the module answers")
        .expect("it is removed");
    let client = &mut machine.machine.client;
    let resumed = client.resume(ResumeRequest::default()).await;
    resumed.expect("it runs on");
    let (said, _) = machine.back(1, true).await;
    told.check("a rewind then", "(unchanged) a snapshot or a fork", &said);
    // Its timer slept through the reading of all of its memory, while it was
    // held, and says so.
    let held = "sed -i '/^timer, .*: slept/d' /tmp/errors";
    machine.machine.run("held", held).await;
    let well = working::well(&machine.machine, &before).await;
    told.check("the machine", "true", &well.to_string());

    // Woken from its state and memory by another vmm, and marked there.
    let woken = machine.machine.carried(|_| {}).await;
    let before = woken.run("before", WARNINGS).await;
    let mut woken = keeping(&mut told, woken).await;
    let (said, _) = woken.back(3, true).await;
    told.check("woken, marked, copied back", "exact", &said);
    woken.machine.run("held", held).await;
    let well = working::well(&woken.machine, &before).await;
    told.check("the woken machine", "true", &well.to_string());
    if told.wrong > 0 {
        woken.machine.print_console();
    }
    woken.machine.end().await;
    println!("{} not as wanted", told.wrong);
    told.wrong == 0
}
