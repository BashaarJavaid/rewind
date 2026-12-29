# Rewind

[![CI](https://github.com/BashaarJavaid/rewind/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/BashaarJavaid/rewind/actions/workflows/ci.yml)

**Rewind puts a running [Virtax](https://github.com/boxd-sh/virtax) machine back to a marked instant, in place:** the same VMM process and the same KVM machine go on.

It is for tests that all start from one state, for snapshot fuzzing, and for trying again from a known state.

**914 us** in the median to put back 1,000 consecutive pages, the same ones written again each time (99th percentile 1,143 us): copy-back mode, our standalone VMM with no worker, AMD bare metal, 2026-12-29. <!-- number: MEASUREMENTS.md §2 metal, 1,000 pages, copy-back, The call and its p99 -->

> **The product command is slower.** `vx machine rewind` uses release mode: with 1,170 pages to put back it holds the machine still for 4,535 us, and takes 10,221 us as a whole command. <!-- number: MEASUREMENTS.md §4 metal, pages back, held still and the whole command, medians -->
>
> **Scope today:** one virtual processor, x86-64, measured on AMD, exact on one nested Intel host and, in the loop test alone, on a second, no network device. A rewind is refused when the machine used a disk since the mark, a read too.

<!-- SLOT video: the link to the video goes here -->

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/chart/dark.svg">
  <img src="docs/chart/light.svg" width="760" alt="Bar chart, inputs a second on Valkey over 30 s on bare metal, medians of three runs. Stock Virtax at its best setting, 8 at a time: 26.8. Rewind through the worker, one machine, like for like: 51.8 (1.9 times stock); four machines: 192.8 (7.2 times stock). Standalone with no worker, one machine: release 89.6 (3.3 times stock), copy-back 168.0 (6.3 times stock).">
</picture> <!-- number: MEASUREMENTS.md §3 metal fair, 30 s; drawn from there by docs/chart/draw.py -->

```
$ vx machine mark $M --hash
The machine mch_fac4e849f980dfade9b3 is marked.
$ vx machine rewind $M --hash
The machine mch_fac4e849f980dfade9b3 is back at its mark: 2.2 MiB written since were put back, and it was held still 4.0 ms.
```

One run on a nested host. After each answer `--hash` prints five hashes, left out here: they were the same both times.

```mermaid
flowchart TD
    cli["vx or the Rust SDK"] --> control["control node"]
    control --> worker["worker"]
    worker --> vmm["VMM, one process with one KVM machine"]
    tests["test suites and fuzzer, with no worker"] --> vmm
    vmm -->|mark| keep["read and keep processor, clocks, chips and devices"]
    keep --> freeze["freeze the memory"]
    vmm -->|rewind| check["refuse if something is seen that cannot be put back"]
    check --> pages["set changed MSRs back, then release or copy back the pages written since"]
    pages --> rest["set devices, chips, clocks and processor back"]
    rest --> oracle["if asked, the oracle hashes the machine"]
    freeze --> oracle
    freeze --> layers["host module, frozen layers and one on top for new writes"]
    pages --> layers
```

Virtax v0.1.21 rolls back by [starting a new machine from an older point](https://github.com/boxd-sh/virtax/blob/v0.1.21/README.md?plain=1#L69), and its VMM has [no order that puts a running machine back](https://github.com/boxd-sh/virtax/blob/v0.1.21/worker/vmm/proto/virtax/vmm/vmm.proto#L8-L29). Rewind adds one. The feature is in [`patches/`](patches/), and [`rewind/`](rewind/) holds its test suites. Its first use is a coverage-guided fuzzer.

**More:** [how it works, and every limit](docs/DETAILS.md) · [how to run it](RUNNING.md) · [measurements](MEASUREMENTS.md)

## The proof

**The oracle.** [`Vm::oracle`](patches/0002-mark-and-rewind.patch#L1255) takes five SHA-256 hashes: of all memory, the processor, the TSC, the interrupt chips with the KVM clock, and the devices. A rewind is exact when all five are the mark's. On bare metal and on a nested host, both AMD, in both modes:

- a loop of 1,000 rewinds: **1,000 of 1,000 exact**; a guest with processes, timers and memory at work: 1,000 of 1,000 exact; <!-- number: MEASUREMENTS.md §1 metal and nested, loop and working -->
- machines marked at a random moment, and every device changed and put back: all exact;
- 25 refusals on bare metal (2026-12-29) and 22 on the nested host (2026-12-28), and a rewind that fails half way: passed. <!-- number: MEASUREMENTS.md §1, the text above the tables, metal and nested -->

**What refuses.** A disk used since the mark, resized memory, a plugged device and [most else that cannot be undone](docs/DETAILS.md#the-proof) refuse the rewind, with the reason, before anything is touched. Not all does: a vsock stream opened since the mark is [ended](patches/0002-mark-and-rewind.patch#L1920-L1926). A rewind can also fail once it has begun, as when KVM does [not take an MSR back](patches/0002-mark-and-rewind.patch#L313-L322); the machine can then only be stopped.

**The negative controls.** An oracle that always says "equal" proves nothing. So a build for tests can leave one part out of every rewind, and the check fails unless that is told, in the right class. There are 14, and each was told on both AMD hosts: <!-- number: MEASUREMENTS.md §1, controls, and the text above --> among them the TSC not set back, one written page left as it is, and a kept page copied from a later run instead of from the mark. One, a left-out TLB flush, no hash can see; KVM's own flush counter tells it.

**CI does part of this on each push to `main`.** On [a hosted runner](.github/workflows/ci.yml), with nested KVM and the release's host module, a machine on our standalone VMM is rewound 1,000 times in each mode, and all five hashes have to be the mark's each time; then each of the 14 broken rewinds has to be told. CI also shows that all patches apply to Virtax v0.1.21 and compile, that those of their tests that need no machine pass, and that every table of `MEASUREMENTS.md` and the chart follow byte for byte from the logs in this repository. It does not run the other suites, `vx machine rewind`, the fuzz loop or the batched release, and no time is measured there.

**It caught a fault of ours.** On a machine marked at a random moment, one word of memory differed after each rewind. The mark had caught the balloon device half way, and the oracle's own second look at the devices let it go on. Memory is now [hashed before the devices go on](patches/0002-mark-and-rewind.patch#L1250-L1271).

## What we learned about KVM and Virtax

- **The TSC is [set back by its offset](patches/0002-mark-and-rewind.patch#L504-L516), not by its MSR:** when the TSC is stable and was written before, KVM takes a write by the host [within a second of what it expects](https://github.com/torvalds/linux/blob/v6.18/arch/x86/kvm/x86.c#L2834-L2868) for an attempt to synchronise processors, and keeps the offset it had.
- **MSRs go back [before memory](patches/0002-mark-and-rewind.patch#L1595-L1598):** a write of the wall-clock MSR has KVM [write the guest's memory](https://github.com/torvalds/linux/blob/v6.18/arch/x86/kvm/x86.c#L4146).
- **The local APIC is [set twice](patches/0002-mark-and-rewind.patch#L439-L446):** KVM [works the processor priority out](https://github.com/torvalds/linux/blob/v6.18/arch/x86/kvm/lapic.c#L3208-L3216) from the interrupts in service that it had counted before the set, and counts the new ones after. The second set has it right.
- **Virtax's own layers are enough:** a mark has the host module [freeze](patches/0002-mark-and-rewind.patch#L1462) the memory, and a rewind has it [release](patches/0002-mark-and-rewind.patch#L1083-L1097) the pages written since. In copy-back mode the VMM [writes the pages it keeps](patches/0004-rewind-copy-back.patch#L184-L194) back itself. The module needs no new call.
- **On Intel a mark has to write the registers back first:** KVM there [sets the accessed bit](https://github.com/torvalds/linux/blob/v7.0/arch/x86/kvm/vmx/vmx.c#L3816-L3828) of every segment but the LDT's when it is set, and an unused one can read without it. So a mark [has KVM set what it just read](patches/0005-intel-segments.patch#L36), and reads it again. Without that no rewind on our Intel host was exact.
- **The TLB flush is needed:** with copy-back and our flush left out, a guest can find its memory torn. On that Intel host, with the machine kept on one processor, it did in 3 of 5 runs, after 8, 272 and 1,193 rewinds; with the flush in none of 5 runs of 2,000. <!-- number: MEASUREMENTS.md §12, a guest that breaks --> On bare-metal AMD (2026-12-28 and 29) it happened in one of eight runs without the flush, with the machine free to move, after 1,582 rewinds; in none of eight with it. <!-- number: MEASUREMENTS.md §7 metal and bare -->

## Numbers

Bare metal, an Amazon EC2 c6a.metal (AMD EPYC 7R13), on 2026-12-29 (UTC), with patches 0005 to 0007 in. Medians, with the lowest and the highest: of five runs, of three for the fuzz loop, and of 30 machines for the mark.

| Standalone VMM: one rewind, as its caller sees it | |
|---|---|
| 100 pages written, copy-back | 640 us (611 to 663) <!-- number: MEASUREMENTS.md §2 metal, 100 pages, copy-back, The call --> |
| 1,000 pages written, copy-back | 914 us (899 to 963) <!-- number: MEASUREMENTS.md §2 metal, 1,000 pages, copy-back, The call --> |
| 1,000 pages written, release | 3,271 us (3,212 to 3,404) <!-- number: MEASUREMENTS.md §2 metal, 1,000 pages, release, The call --> |
| 10,000 pages written, copy-back | 26,270 us (25,358 to 27,056) <!-- number: MEASUREMENTS.md §2 metal, 10,000 pages, copy-back, The call --> |
| 10,000 pages written, release | 24,683 us (24,662 to 25,470) <!-- number: MEASUREMENTS.md §2 metal, 10,000 pages, release, The call --> |
| A mark | 17.5 ms (13.8 to 25.8) <!-- number: MEASUREMENTS.md §2 metal, A mark --> |
| **Our patched worker: the public command, 1,170 pages put back** | |
| `vx machine rewind`, the whole command | 10,221 us (9,949 to 10,347) <!-- number: MEASUREMENTS.md §4 metal, the whole command --> |
| of it, the machine held still | 4,535 us (4,527 to 4,618) <!-- number: MEASUREMENTS.md §4 metal, held still --> |
| `vx machine get`, which does nothing to the machine | 8,164 us (8,102 to 8,199) <!-- number: MEASUREMENTS.md §4 metal, vx machine get --> |
| **Fuzz loop on Valkey, inputs a second, runs of 30 s** | |
| Stock Virtax v0.1.21, a new machine for each input | 26.8 (26.3 to 28.5) <!-- number: MEASUREMENTS.md §3 metal fair, stock, 8/28, 30 s --> |
| **Rewind through our patched worker, one machine: like for like** | 51.8 (51.7 to 51.9), **1.9 times** stock <!-- number: MEASUREMENTS.md §3 metal fair, 30 s, through the worker, 1 --> |
| Rewind through our patched worker, four machines | 192.8 (188.6 to 193.5), **7.2 times** stock <!-- number: MEASUREMENTS.md §3 metal fair, 30 s, through the worker, 4 --> |
| Standalone, release, one machine | 89.6 (87.0 to 89.8), **3.3 times** stock <!-- number: MEASUREMENTS.md §3 metal fair, 30 s, release, 1 --> |
| Standalone, copy-back, one machine | 168.0 (164.5 to 175.2), **6.3 times** stock <!-- number: MEASUREMENTS.md §3 metal fair, 30 s, copy-back, 1 --> |
| Standalone, release, four machines | 331.3 (317.6 to 339.2), **12.4 times** stock <!-- number: MEASUREMENTS.md §3 metal fair, 30 s, release, 4 --> |
| Standalone, copy-back, four machines | 649.2 (642.3 to 656.0), **24.2 times** stock <!-- number: MEASUREMENTS.md §3 metal fair, 30 s, copy-back, 4 --> |

- **What the baseline is.** Stock Virtax starts a new machine from a point for each input, through the public Rust SDK, with machines started ahead, eight at a time: the best of four settings at 30 s. Coverage steering is off. One machine of ours takes inputs from the same list in the same order; of four, three have other mutations.
- **1.9 times, over 30 s on Valkey, is the figure to quote for the product:** both sides then go through the SDK, the control node and the worker. Our runs there came after stock's block, not in turn with it. The standalone loop has no worker and gives inputs through shared memory, so its lead is not the rewind's alone.
- **These ratios replace higher ones.** On 2026-12-28 we had 4.0 to 30 times, against a baseline that let machines being stopped pile up. New are [the fix](fuzz/exec/src/stock.rs#L323) and a check for a quiet host around stock's runs; it was started anew before each run then too. <!-- number: MEASUREMENTS.md §3, the ratios of the first session -->
- **The ratio grows with the length of a run,** as stock slows down within one: through the worker, one machine has 1.9 times over 30 s, 2.6 over 120 s (three runs a side each) and 3.3 over 300 s (one a side, with 3 failed inputs in stock's). At 120 and 300 s no other setting of stock was tried. <!-- number: MEASUREMENTS.md §3 metal fair, through the worker, 1 -->
- **With coverage steering, copy-back gains less:** 68.9 inputs a second on one Valkey machine against 52.0 with release, 1.3 times as many (bare metal, 2026-12-28). <!-- number: MEASUREMENTS.md §3 bare feedback, valkey, 1 machine -->
- **A real target takes longer.** On Valkey the steps of a rewind add up to 1,370 us with copy-back and 2,462 us with release (bare metal, 2026-12-28). <!-- number: MEASUREMENTS.md §3 bare phases, valkey, the rewind, sum of the medians --> [More](docs/DETAILS.md#reading-the-numbers).
- **The logs behind this table** are in [`measurements/logs/2026-12-29-bare-metal`](measurements/logs/2026-12-29-bare-metal/), and those behind every other table of `MEASUREMENTS.md` in the folders beside it, with the commands that make the tables from them.

## What it unlocks

**A fuzz loop** ([`fuzz/`](fuzz/)). One machine is marked when its target is ready; each input runs in it and is undone by a rewind, with all it did to the target and to the guest's kernel. The targets are Valkey 9.2.2 and Virtax's own host module, loaded inside a guest. On bare metal, on 2026-12-29, 64 machines of each target side by side ran 3,587,038 executions in ten minutes; the oracle looked at 3,523 of the rewinds, and all were exact. Nothing crashed, and the 47 inputs over their time budget were not looked at. <!-- number: MEASUREMENTS.md §9 metal, all, and the text under the table --> Earlier ones, nested, ran 1,159,452 executions, with 1,111 of 1,111 rewinds exact. **The bad news of those:** all seven crash records were one bug, by its key, in our own harness, which could also overwrite its coverage map in the older module legs; it is fixed in [dbc7ca0](https://github.com/BashaarJavaid/rewind/commit/dbc7ca02d879699f11658748c272bd356c4eafef). 6,063 inputs ran over their time budget: all 142 of the module's were run again, and 48 are only slow and 94 stand still through our own harness, none counted as a defect of Virtax; of Valkey's 5,921, the 601 run again all end, and 5,320 were not run again. <!-- number: MEASUREMENTS.md §9 nested, all, and the text under the table --> Of two bugs we planted, it found the one in the module in 8 of 8 campaigns and the one in Valkey in 1 of 26 (nested, before the final build). <!-- number: MEASUREMENTS.md §10 earlier planted -->

- **`vx machine mark` and `vx machine rewind`** ([0040](patches/0040-worker-mark-and-rewind.patch), [0041](patches/0041-control-mark-and-rewind.patch), [0042](patches/0042-sdk-and-vx-mark-and-rewind.patch)): the same for a machine of a real worker, through the API, the Rust SDK and the CLI.
- **[Backtracking](harness/amb/):** a guest program calls `guess(n)` and `fail()` and becomes a search. The way to the latest guess is run again, not restored.
- **[Points as corpus](fuzz/points/):** a crash is kept as a Virtax point that stock v0.1.21 can open. Campaigns from states picked by a rule did no better than chance.
- **[The dirty-page view](view/):** which pages an input wrote, and [whose they were](view/pictures/).

## Limits

- One vCPU, x86-64, started by a kernel and not by firmware, memory in Virtax's host module, no network device, `no-kvmapf` on the kernel's command line. Virtax v0.1.21 only.
- **Measured on AMD; on Intel, exact on one nested host and, in the loop test alone, on a second.** On a Xeon 6975P-C with Linux 7.0, on 2026-12-29, the loop, a working guest, machines marked at a random moment and the devices were all exact, in both modes. There 13 of the 14 controls were told as they stood, the TLB one only with the machine kept on one processor. Three refusals could not be brought about. On a CI runner of the same model the loop was exact in both modes and all 14 were told. <!-- number: MEASUREMENTS.md §12 --> Bare metal and `vx machine rewind` were not run on Intel, and we claim no speed there ([§12](MEASUREMENTS.md#12-on-an-intel-host-nested)). Arm is not supported.
- **AVIC was never run.** Linux 6.18 [turns it on by default](https://github.com/torvalds/linux/blob/v6.18/arch/x86/kvm/svm/avic.c#L1182-L1184) on Zen 4 and later with x2AVIC.
- **Disks do not come back.** Any request to one since the mark, a read too, refuses the rewind. Work has to be on tmpfs, and programs loaded before the mark.
- What left the machine does not come back: packets, console output, the host's time. It is not deterministic replay.
- The guest's random generator goes back with its memory, so random numbers drawn after a rewind can repeat. Do not make keys in a machine that is rewound.
- What is under way inside KVM can go unseen, by the rewind and by the oracle. In the fuzz loop the oracle looks at one rewind in 1,000.
- A machine has one mark, and keeps it once it was put back.
- `vx machine rewind` needs our worker, control node, VMM and `vx`, and a machine made with the label `rewind=true`.
- The patches [0006](patches/0006-disk-use-count.patch) and [0007](patches/0007-rewind-guards.patch) ran on Intel only in that CI run, and their refusals not at all. [What else was not run](docs/DETAILS.md#limits), and [what the session of 2026-12-29 left out](MEASUREMENTS.md#13-the-second-session-on-bare-metal-the-host-and-the-checks).
- **One check failed once on bare metal:** of `harness/amb`, a case whose guest fails at random and has to be caught at it. It drew no failure after its last rewind, so there was nothing to catch: [the test's own chance](MEASUREMENTS.md#13-the-second-session-on-bare-metal-the-host-and-the-checks), not a rewind. Run 300 times more, nested, 4 ended the same way, and every rewind in all 300 was exact. <!-- number: MEASUREMENTS.md §13, the text under the checks -->

[Every limit we know of](docs/DETAILS.md#limits), and [what came out worse than hoped](MEASUREMENTS.md#11-what-is-worse-than-hoped-and-what-is-not-here).

## What comes next

Not built, in the order we would build it:

- **Copy-back in `vx machine rewind`.** The VMM has both ways to put a page back; the worker's order leaves the choice at its default, release ([0040](patches/0040-worker-mark-and-rewind.patch#L628-L631)). Passing the choice through the worker, the control node and `vx` would bring the faster way to the product command. We left it out because it could not be measured on bare metal in the time we had.
- **A mark for each guess.** Backtracking now runs a guess again from the first mark ([details](docs/DETAILS.md#what-it-unlocks)). The module's layers do not allow more than one mark to go back to.
- **Times on Intel, and a host with AVIC.** Intel was nested only, with no time taken, and AVIC was never on.

## What is new

**Everything in this repository was made during the hackathon.** The first commit is of 2026-12-26. Virtax, Valkey, Linux and the crates are [not ours](docs/DETAILS.md#what-is-ours-and-what-is-not).

**Not a new idea:** resetting a virtual machine quickly in order to fuzz it. [Nyx](https://www.usenix.org/conference/usenixsecurity21/presentation/schumilo) and [Nyx-Net](https://arxiv.org/abs/2111.03013), [Snapchange](https://github.com/awslabs/snapchange) and [syzkaller's snapshot mode](https://github.com/google/syzkaller/blob/master/executor/snapshot.h) do it. Backtracking by snapshots is from [Bugnion, Chipounov and Candea, HotOS 2013](https://www.usenix.org/conference/hotos13/session/bugnion). boxd [restores a checkpoint](https://docs.boxd.sh/how-it-works/checkpoints) of a machine in its cloud in place, with its disk, which we do not put back, as "a reboot into the captured state". What differs here is where it happens: inside the VMM of a platform that runs machines for other purposes, on the layers that its memory has already, under its own worker and API, and with its points as the corpus.

**Four bugs in Virtax**, reported by us; the maintainers confirmed them by reading and opened the issues ([how each was seen](docs/DETAILS.md#what-was-found)):

- [#3071](https://github.com/boxd-sh/virtax/issues/3071): with a limit under two pages for memory in RAM, touching a machine's memory waits for ever.
- [#3072](https://github.com/boxd-sh/virtax/issues/3072): a worker starts and stops machines more slowly the longer it runs.
- [#3073](https://github.com/boxd-sh/virtax/issues/3073): of two machines started at the same instant, one start can end the other's VMM.
- [#3074](https://github.com/boxd-sh/virtax/issues/3074): a device whose driver takes DRIVER_OK back without a reset is skipped when the state is saved. Not reproduced.

## Where to look

- [`patches/`](patches/): start with [the mark, the refusals and the order of a rewind](patches/0002-mark-and-rewind.patch#L1457), then [the processor and the clocks](patches/0002-mark-and-rewind.patch#L245). [The reading path](docs/DETAILS.md#reading-path) has five places.
- [docs/DETAILS.md](docs/DETAILS.md): each part in full, the state row by row, what the oracle leaves out, every refusal, every limit.

**Licences.** Our own code is Apache-2.0, and each patch has the licence of the files it changes; for the VMM, the worker and the control node that is PolyForm Noncommercial 1.0.0 with the Virtax Small Company Exception. [LICENSE](LICENSE) names the files, and [the table](docs/DETAILS.md#licences) and [NOTICE](NOTICE) say the rest.

Required Notice: Copyright (c) 2026 Azin Tech Operating Company B.V.
