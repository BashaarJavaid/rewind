//! Each refusal, brought about on purpose. The VMM is a build for tests,
//! which hashes the machine before and after it refuses a rewind and begins
//! its answer with what it found.

use std::time::{Duration, Instant};

use virtax_host_module::{Control, MemoryLayerName};
use virtax_machine::{Bytes, HostFile};
use virtax_vmm::proto::saved::Queue;
use virtax_vmm::*;

use crate::standalone::{Files, Odd, Standalone, net};

const TAP: &str = "rewind-tap0";
const UNCHANGED: &str = "(unchanged) ";

#[derive(Default)]
pub struct Told {
    pub wrong: u32,
}

impl Told {
    pub fn check(&mut self, what: &str, wanted: &str, said: &str) {
        let right = said.contains(wanted);
        self.wrong += u32::from(!right);
        println!("{} {what}: {said}", if right { "ok   " } else { "WRONG" });
    }
}

async fn mark(machine: &mut Standalone) -> String {
    match machine.client.mark(MarkRequest { hash: false }).await {
        Ok(_) => "marked".into(),
        Err(status) => status.message().to_owned(),
    }
}

async fn rewind(machine: &mut Standalone, coverage: Option<Range>) -> String {
    let request = RewindRequest {
        hash: true,
        coverage,
        copy_back: machine.copy_back,
        ..Default::default()
    };
    match machine.client.rewind(request).await {
        Ok(reply) if reply.get_ref().refused.is_empty() => "rewound".into(),
        Ok(reply) => reply.into_inner().refused,
        Err(status) => format!("failed: {}", status.message()),
    }
}

/// A machine that is refused its mark.
async fn unmarked(told: &mut Told, files: &Files, what: &str, odd: Odd, wanted: &str) {
    let mut machine = Standalone::boot_odd(files, &odd).await;
    told.check(what, wanted, &mark(&mut machine).await);
    machine.end().await;
}

pub async fn run(files: &Files) -> bool {
    let mut told = Told::default();
    let odd = Odd::default;
    let two = Odd {
        cpus: Some(2),
        ..odd()
    };
    unmarked(&mut told, files, "two processors", two, "one processor").await;
    let netted = Odd {
        tap: Some(TAP),
        ..odd()
    };
    unmarked(&mut told, files, "a net at the mark", netted, "with a net").await;
    let firmware = Odd {
        firmware: true,
        ..odd()
    };
    unmarked(
        &mut told,
        files,
        "started by firmware",
        firmware,
        "by firmware",
    )
    .await;
    let counting = Odd {
        append: "lapic=notscdeadline",
        ..odd()
    };
    unmarked(
        &mut told,
        files,
        "a timer that counts",
        counting,
        "counts down",
    )
    .await;

    let plain = Odd {
        plain: true,
        ..odd()
    };
    let wanted = "in the host module's memory";
    unmarked(&mut told, files, "memory of the vmm's own", plain, wanted).await;
    let later = Odd {
        ends_later: true,
        ..odd()
    };
    let wanted = "page faults that KVM ends later";
    unmarked(&mut told, files, "without no-kvmapf", later, wanted).await;
    let scaled = Standalone::boot(files).await;
    let mut scaled = scaled
        .carried(|state| state.processors[0].tsc_khz /= 2)
        .await;
    let said = mark(&mut scaled).await;
    told.check("a TSC of another rate", "runs at another rate", &said);
    scaled.end().await;

    let mut machine = Standalone::boot(files).await;
    machine.ready().await;
    let said = machine
        .run(
            "spoil",
            "V=/sys/bus/virtio/drivers/virtio_balloon; D=$(basename $(ls -d $V/virtio*)); P=$(readlink -f /sys/bus/virtio/devices/$D/..); echo $D > $V/unbind; /tmp/rewind-work spoil $P",
        )
        .await;
    println!("  a device started on a queue outside memory: {said}");
    let said = mark(&mut machine).await;
    told.check("a device that needs a reset", "needs a reset", &said);
    machine.end().await;

    processor(&mut told, files).await;
    deep(&mut told, files).await;
    came_back(&mut told, files).await;
    left(&mut told, files).await;

    // One machine for what does not spoil its mark.
    let mut machine = Standalone::boot(files).await;
    machine.ready().await;
    let said = rewind(&mut machine, None).await;
    told.check("no mark", "has no mark", &said);
    machine
        .run(
            "listen",
            "/tmp/rewind-work listen >/dev/null 2>&1 & sleep 0.5; cat /tmp/listen",
        )
        .await;
    let (saying, said) = tokio::sync::mpsc::channel(1);
    let mut client = machine.client.clone();
    let calling = tokio::spawn(async move {
        let _ = client
            .call(tokio_stream::wrappers::ReceiverStream::new(said))
            .await;
    });
    saying
        .send(CallRequest {
            method: "/rewind.Nothing/Answers".into(),
            said: Some(Characters { bytes: Vec::new() }),
        })
        .await
        .expect("the call goes out");
    tokio::time::sleep(Duration::from_millis(300)).await;
    let said = mark(&mut machine).await;
    told.check("a stream open at the mark", "stream between", &said);
    calling.abort();
    drop(saying);
    let said = mark(&mut machine).await;
    told.check("(the stream ended)", "marked", &said);
    let out = Range {
        at: 1 << 40,
        size: 4096,
    };
    let said = rewind(&mut machine, Some(out)).await;
    told.check("coverage outside memory", "(unchanged) the coverage", &said);
    let said = rewind(&mut machine, None).await;
    told.check("(and then)", "rewound", &said);
    let said = mark(&mut machine).await;
    told.check("a mark after a rewind", "keeps that one", &said);
    machine.end().await;

    let growing = Odd {
        growth: 512,
        ..odd()
    };
    let mut machine = Standalone::boot_odd(files, &growing).await;
    machine.ready().await;
    told.check("(growing)", "marked", &mark(&mut machine).await);
    let more = ResizeRequest {
        cpus: None,
        memory: Some(1280 << 20),
    };
    machine.client.resize(more).await.expect("it grows");
    let said = rewind(&mut machine, None).await;
    told.check(
        "resized since",
        &format!("{UNCHANGED}the machine's memory was"),
        &said,
    );
    machine.end().await;

    let mut machine = Standalone::boot(files).await;
    machine.ready().await;
    told.check("(a net to come)", "marked", &mark(&mut machine).await);
    let plug = PlugRequest {
        plug: Some(plug_request::Plug::Net(PlugNet {
            net: Some(net("eth0")),
            tap: TAP.into(),
        })),
    };
    machine.client.plug(plug).await.expect("it is plugged in");
    let said = rewind(&mut machine, None).await;
    told.check(
        "a net plugged in since",
        &format!("{UNCHANGED}a device was"),
        &said,
    );
    machine.end().await;

    let mut machine = Standalone::boot(files).await;
    machine.ready().await;
    told.check("(a disk to be read)", "marked", &mark(&mut machine).await);
    machine
        .run(
            "disk",
            "dd if=/dev/vda of=/dev/null bs=4k count=1 skip=60000 2>&1 | tail -1",
        )
        .await;
    let said = rewind(&mut machine, None).await;
    told.check(
        "a disk used since",
        &format!("{UNCHANGED}the machine used its disk"),
        &said,
    );
    machine.end().await;

    let mut machine = Standalone::boot(files).await;
    machine.ready().await;
    told.check("(a freeze to come)", "marked", &mark(&mut machine).await);
    let (control, region) = machine.memory();
    let other = MemoryLayerName::try_from(format!("rewind-{}-other", std::process::id()));
    control
        .freeze(&region.name, &other.expect("a name"))
        .expect("the module answers")
        .expect("it is frozen");
    let said = rewind(&mut machine, None).await;
    told.check(
        "frozen by another since",
        &format!("{UNCHANGED}a snapshot"),
        &said,
    );
    machine.end().await;

    // A machine that does not look at its events leaves them pending.
    let mut machine = Standalone::boot(files).await;
    machine.ready().await;
    machine
        .run("deaf", "cd /sys/bus/platform/drivers/acpi-ged; for d in ACPI*; do echo $d > unbind; done; ls | grep -c ACPI")
        .await;
    told.check(
        "(a power button to come)",
        "marked",
        &mark(&mut machine).await,
    );
    let mut client = machine.client.clone();
    let stopping = tokio::spawn(async move { client.stop(StopRequest { grace: Some(3.0) }).await });
    tokio::time::sleep(Duration::from_millis(500)).await;
    let said = rewind(&mut machine, None).await;
    told.check(
        "an event not taken yet",
        &format!("{UNCHANGED}the machine was told"),
        &said,
    );
    let _ = stopping.await;
    machine.end().await;

    println!("{} not as wanted", told.wrong);
    told.wrong == 0
}

/// What a machine does to its processor that cannot be put back. The mark
/// taken first stays good through every refusal, that of another mark too.
async fn processor(told: &mut Told, files: &Files) {
    let mut machine = Standalone::boot(files).await;
    machine.ready().await;
    machine.run("msrs", "/tmp/rewind-work msr 10 0").await;
    let request = MarkRequest { hash: true };
    let marked = machine.client.mark(request).await.expect("it is marked");
    let marked = marked.into_inner().state_hash;
    let flip = |msr: &str, bits: &str| format!("/tmp/rewind-work msr {msr} {bits}");
    let svme = flip("c0000080", "1000");
    println!("  EFER with SVME: {}", machine.run("on", &svme).await);
    let said = mark(&mut machine).await;
    told.check("ready to run machines", "machines of its own", &said);
    let said = rewind(&mut machine, None).await;
    let wanted = format!("{UNCHANGED}the machine's kernel made ready to run machines");
    told.check("ready to since the mark", &wanted, &said);
    println!("  EFER without: {}", machine.run("off", &svme).await);

    let fence = flip("c0011029", "2");
    println!("  DE_CFG flipped: {}", machine.run("flip", &fence).await);
    let said = rewind(&mut machine, None).await;
    let wanted = format!("{UNCHANGED}the MSR 0xc0011029 changed");
    told.check("DE_CFG changed", &wanted, &said);
    println!("  DE_CFG back: {}", machine.run("back", &fence).await);

    let request = RewindRequest {
        hash: true,
        copy_back: machine.copy_back,
        ..Default::default()
    };
    let said = match machine.client.rewind(request).await {
        Ok(reply) if !reply.get_ref().refused.is_empty() => reply.into_inner().refused,
        Ok(reply) if reply.get_ref().state_hash == marked => "exact".into(),
        Ok(_) => "MISMATCH".into(),
        Err(status) => status.message().to_owned(),
    };
    told.check("(then, to the first mark)", "exact", &said);

    let branches = format!("{0}; {0}", flip("1d9", "1"));
    machine.run("branches", &branches).await;
    let said = rewind(&mut machine, None).await;
    let wanted = format!("{UNCHANGED}the MSR 0x1d");
    told.check("last branches recorded", &wanted, &said);
    machine.end().await;
}

/// The queue of the machine's disk: where it is and where it stands.
async fn queue(machine: &mut Standalone) -> Queue {
    let client = &mut machine.client;
    let paused = client.pause(PauseRequest::default()).await;
    paused.expect("it is paused");
    let state = client.save(SaveRequest::default()).await;
    let state = saved::decode(&state.expect("it is saved").into_inner().bytes);
    let resumed = client.resume(ResumeRequest::default()).await;
    resumed.expect("it runs on");
    let mut devices = state.expect("its state").devices.into_iter();
    let disk = devices.find(|device| device.name == "root");
    let transport = disk.and_then(|disk| disk.transport);
    transport.expect("the disk").queues.remove(0)
}

/// A disk used since the mark whose queue is again where it was, which its
/// state does not tell: a position has 16 bits, and a disk that is reset
/// begins again at 0.
async fn came_back(told: &mut Told, files: &Files) {
    const ROUND: u32 = 1 << 16;
    const ANEW: &str = "cd /sys/bus/virtio/drivers/virtio_blk; for d in virtio*; do echo $d > unbind; echo $d > bind; cd -P $d/..; pwd; done";
    let wanted = format!("{UNCHANGED}the machine used its disk");
    let same = |same: bool| if same { "the mark's" } else { "another" };

    let mut machine = Standalone::boot(files).await;
    machine.ready().await;
    told.check("(a disk to go round)", "marked", &mark(&mut machine).await);
    let then = queue(&mut machine).await;
    let said = rewind(&mut machine, None).await;
    told.check("(not used yet)", "rewound", &said);
    for rounds in 1..=2 {
        let read = format!("/tmp/rewind-work read /dev/vda {ROUND}");
        let read = machine.run(&format!("round{rounds}"), &read).await;
        let now = queue(&mut machine).await;
        let what = format!("(where its queue is, after {read})");
        told.check(&what, "the mark's", same(now == then));
        let said = rewind(&mut machine, None).await;
        let what = format!("a disk used {} times since", rounds * ROUND);
        told.check(&what, &wanted, &said);
    }
    machine.end().await;

    // With the driver new to the disk, that has had one request, which it is
    // given again when it is reset and started on the same ring. The root is
    // gone with the driver's first: nothing on it can be read from then on.
    let mut machine = Standalone::boot(files).await;
    machine.ready().await;
    let device = machine.run("anew", ANEW).await;
    told.check("(a disk to be reset)", "marked", &mark(&mut machine).await);
    let then = queue(&mut machine).await;
    let reset = format!("/tmp/rewind-work reset {device}");
    let reset = machine.run("reset", &reset).await;
    println!("  {device}: {reset}");
    let back = queue(&mut machine).await == then;
    told.check("(where its queue is, reset)", "the mark's", same(back));
    let said = rewind(&mut machine, None).await;
    told.check("a disk used and reset since", &wanted, &said);
    machine.end().await;

    // A driver may not take DRIVER_OK back without a reset. The state of a disk
    // whose driver did has no position.
    let mut machine = Standalone::boot(files).await;
    machine.ready().await;
    let stop = "/tmp/rewind-work stop $(cd -P /sys/block/vda/device/..; pwd)";
    let status = machine.run("stop", stop).await;
    let what = format!("(a disk not running, {status})");
    told.check(&what, "marked", &mark(&mut machine).await);
    let then = queue(&mut machine).await;
    let read = machine.run("one", "/tmp/rewind-work read /dev/vda 1").await;
    let back = queue(&mut machine).await == then;
    let what = format!("(where its queue is, after {read})");
    told.check(&what, "the mark's", same(back));
    let said = rewind(&mut machine, None).await;
    told.check("a disk not running, and used since", &wanted, &said);
    machine.end().await;

    // The same of one that is started only after the mark.
    let mut machine = Standalone::boot(files).await;
    machine.ready().await;
    let device = machine.run("anew", ANEW).await;
    let ready = format!("/tmp/rewind-work ready {device}; echo ready");
    machine.run("ready", &ready).await;
    told.check(
        "(a disk to be started)",
        "marked",
        &mark(&mut machine).await,
    );
    let then = queue(&mut machine).await;
    let start = format!("/tmp/rewind-work start {device}; /tmp/rewind-work stop {device}");
    let status = machine.run("start", &start).await;
    let back = queue(&mut machine).await == then;
    let what = format!("(where its queue is, {status})");
    told.check(&what, "the mark's", same(back));
    let said = rewind(&mut machine, None).await;
    told.check("a disk started, used and stopped since", &wanted, &said);
    machine.end().await;
}

/// A machine without its processor, and one that has ended itself.
async fn left(told: &mut Told, files: &Files) {
    const ENDED: &str = "the machine has ended itself";
    let mut machine = Standalone::boot(files).await;
    machine.ready().await;
    // Which reads the disk to find it.
    machine.run("once", "sleep 0").await;
    told.check("(a processor to go)", "marked", &mark(&mut machine).await);
    machine
        .run(
            "eject",
            "{ sleep 0.3; /tmp/rewind-work eject; } >/dev/null & echo soon",
        )
        .await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    let wanted = "the machine gave its processor up";
    let said = rewind(&mut machine, None).await;
    told.check(
        "a processor given up since",
        &format!("{UNCHANGED}{wanted}"),
        &said,
    );
    let said = mark(&mut machine).await;
    told.check("a processor given up", wanted, &said);
    machine.end().await;

    // It resets by a triple fault, which ends the processor's thread, while
    // rewinds are asked for one after another. They are refused, for it has
    // no mark; but the one that comes as the thread has ended finds none to
    // hold. Whether one does is by chance.
    let resetting = Odd {
        append: "reboot=t",
        ..Odd::default()
    };
    let mut hit = "no rewind came as it ended".to_owned();
    for _ in 0..10 {
        let mut machine = Standalone::boot_odd(files, &resetting).await;
        machine
            .run(
                "end",
                "{ sleep 0.3; echo b >/proc/sysrq-trigger; } >/dev/null & echo soon",
            )
            .await;
        let began = Instant::now();
        while began.elapsed() < Duration::from_secs(2) {
            let request = machine.client.rewind(RewindRequest::default());
            let answer = tokio::time::timeout(Duration::from_secs(5), request).await;
            let Ok(answer) = answer else {
                told.check("a rewind as the machine ends", ENDED, "no answer in 5 s");
                machine.kill();
                return;
            };
            let said = match answer {
                Ok(reply) => reply.into_inner().refused,
                Err(status) => status.message().to_owned(),
            };
            if !said.contains("has no mark") {
                hit = said;
                if hit == ENDED {
                    break;
                }
            }
        }
        machine.end().await;
        if hit == ENDED {
            break;
        }
    }
    told.check("a rewind as the machine ends", ENDED, &hit);
}

/// Marks until the host module takes no layer more: the last good mark stays.
/// Each mark's layer has a name of its own.
async fn deep(told: &mut Told, files: &Files) {
    let mut machine = Standalone::boot(files).await;
    machine.ready().await;
    let control = Control::open().expect("the module's control opens");
    let region = machine.memory().1.name.clone();
    let own = || {
        let regions = control.regions().expect("the module answers");
        let mut regions = regions.expect("it lists them").into_iter();
        let of_machine = regions.find(|listed| listed.region == region);
        of_machine.expect("the machine's").own
    };
    let (mut layers, mut last) = (Vec::new(), Vec::new());
    let said = loop {
        match machine.client.mark(MarkRequest { hash: true }).await {
            Ok(reply) if layers.len() < 100 => {
                last = reply.into_inner().state_hash;
                layers.push(own());
            }
            Ok(_) => break "marked".into(),
            Err(status) => break status.message().to_owned(),
        }
    };
    println!(
        "  marks before the one refused: {}; the first's layer: {}",
        layers.len(),
        layers[0]
    );
    let mut names: Vec<_> = layers.iter().map(ToString::to_string).collect();
    names.sort();
    names.dedup();
    let differ = format!("{} names of {} layers", names.len(), layers.len());
    let wanted = format!("{0} names of {0} layers", layers.len());
    told.check("(a name for each)", &wanted, &differ);
    told.check("a mark too many", "No space left on device", &said);
    let request = RewindRequest {
        hash: true,
        copy_back: machine.copy_back,
        ..Default::default()
    };
    let said = match machine.client.rewind(request).await {
        Ok(reply) if !reply.get_ref().refused.is_empty() => reply.into_inner().refused,
        Ok(reply) if reply.get_ref().state_hash == last => "exact".into(),
        Ok(_) => "MISMATCH".into(),
        Err(status) => status.message().to_owned(),
    };
    told.check("(then, to the last mark)", "exact", &said);

    // The end freezes once more, which takes room for a layer.
    let both = MemoryLayerName::try_from(format!("rewind-{}-both", std::process::id()));
    control
        .merge(&region, &layers[..2], &both.expect("a name"))
        .expect("the module answers")
        .expect("they are merged");
    machine.end().await;
    for layer in &layers[..2] {
        let forgotten = control.forget(layer).expect("the module answers");
        forgotten.expect("it is forgotten");
    }
}

/// A rewind that fails part way: the machine is neither let run on nor saved.
pub async fn torn(files: &Files) -> bool {
    let mut told = Told::default();
    let mut machine = Standalone::boot(files).await;
    machine.ready().await;
    told.check("(a rewind to fail)", "marked", &mark(&mut machine).await);
    let said = rewind(&mut machine, None).await;
    told.check("the rewind", "failed part way", &said);
    let client = &mut machine.client;
    let resumed = client.resume(ResumeRequest::default()).await;
    let said = resumed.map_or_else(|status| status.message().to_owned(), |_| "resumed".into());
    told.check("resume", "can only be stopped", &said);
    let saved = client.save(SaveRequest::default()).await;
    let said = saved.map_or_else(|status| status.message().to_owned(), |_| "saved".into());
    told.check("save", "can only be stopped", &said);
    let stopped = client.stop(StopRequest::default()).await;
    let said = stopped.map_or_else(|status| status.message().to_owned(), |_| "stopped".into());
    told.check("stop", "stopped", &said);
    machine.end().await;
    told.wrong == 0
}

/// A rewind once the host module has put memory written since the mark away,
/// and one to the same mark when it does so no more. The module puts away
/// for the whole host, what was untouched longest first: this is done only
/// when it has nothing at all, not even a layer that something left behind.
pub async fn put_away(files: &Files) -> bool {
    let mut told = Told::default();
    let control = Control::open().expect("the module's control opens");
    let held = control.held().expect("the module says what it holds");
    if held.layers + held.regions + held.room.0 > 0 {
        println!("not run: the module has memory of others: {held:?}");
        return false;
    }
    let mut machine = Standalone::boot(files).await;
    machine.ready().await;
    let request = MarkRequest { hash: true };
    let marked = machine.client.mark(request).await.expect("it is marked");
    let marked = marked.into_inner().state_hash;

    let directory = tempfile::tempdir().expect("a directory for the file");
    let path = directory.path().join("away");
    let file = std::fs::File::create(&path).expect("a file");
    file.set_len(1 << 30).expect("a file of 1 GiB");
    let file = HostFile::from(path);
    let held = control.held().expect("the module says what it holds");
    let keep = Some(Bytes(held.in_memory.0 - (64 << 20)));
    control.put_away(Some(&file), keep).expect("it puts away");
    let own = || {
        let regions = control.regions().ok().flatten().unwrap_or_default();
        regions
            .iter()
            .map(|region| region.away.0 >> 10)
            .sum::<u64>()
    };
    let began = Instant::now();
    while own() == 0 && began.elapsed() < Duration::from_secs(20) {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    println!(
        "put away, of what was written since the mark: {} KiB",
        own()
    );
    let said = mark(&mut machine).await;
    let wanted = "put memory of the machine away";
    told.check("memory put away, a mark", wanted, &said);
    let said = rewind(&mut machine, None).await;
    let wanted = format!("{UNCHANGED}the host module has put memory of the machine away");
    told.check("memory put away", &wanted, &said);

    control
        .put_away(Some(&file), None)
        .expect("it puts no more away");
    // The hash taken first reads all of the memory back.
    let request = RewindRequest {
        hash: true,
        copy_back: machine.copy_back,
        ..Default::default()
    };
    let said = match machine.client.rewind(request).await {
        Err(status) => status.message().to_owned(),
        Ok(reply) if !reply.get_ref().refused.is_empty() => reply.into_inner().refused,
        Ok(reply) if reply.get_ref().state_hash == marked => "exact".into(),
        Ok(_) => "MISMATCH".into(),
    };
    told.check("(the same mark, put away no more)", "exact", &said);

    machine.end().await;
    let off = || control.put_away(None, None).is_ok();
    let ending = Instant::now();
    while !off() && ending.elapsed() < Duration::from_secs(60) {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let held = control.held().expect("the module says what it holds");
    let left = format!("{} of {}", held.put_away.0, held.room.0);
    told.check("(the module's file)", "0 of 0", &left);
    told.wrong == 0
}
