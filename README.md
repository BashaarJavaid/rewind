# Rewind

Rewind puts a **running** [Virtax](https://github.com/boxd-sh/virtax) machine back to an instant it was marked at, in place: the same VMM process and the same KVM virtual machine go on, and no new machine is started. An oracle checks that it is exact, by five hashes over the machine's memory and state, and a change that the VMM can see and cannot undo refuses the rewind, with the reason, before anything is touched. What it cannot see is under [limits](#limits).

Virtax v0.1.21 rolls back by [starting a new machine from an older point](https://github.com/boxd-sh/virtax/blob/v0.1.21/README.md?plain=1#L69), and its VMM has [no order that puts a running machine back](https://github.com/boxd-sh/virtax/blob/v0.1.21/worker/vmm/proto/virtax/vmm/vmm.proto#L8-L29). Rewind adds one, as [patches](patches/) to the VMM, the worker and the control plane. A coverage-guided fuzzer that rewinds after every input is its first use.

**Contents:** [numbers](#numbers) · [how it works](#how-it-works) · [the proof](#the-proof) · [what it unlocks](#what-it-unlocks) · [what was found](#what-was-found) · [reading path](#reading-path) · [how to run it](#how-to-run-it) · [what is new](#what-is-new) · [limits](#limits) · [licences](#licences)

## Numbers

Every measured number comes from [MEASUREMENTS.md](MEASUREMENTS.md), which says of each table on what host, when and with what command it was made. Limits such as "1,500 pages" are constants in the code, and are linked to it.

**Nested** means that the host is itself a virtual machine. Every exit of a guest costs more there, and we were advised not to benchmark on such hosts. **Bare metal is the one to quote:** one Amazon EC2 c6a.metal (AMD EPYC 7R13, 192 processors, Linux 7.0), on 2026-12-28 and into 2026-12-29 (UTC). The nested host is an AMD EPYC with 16 processors, on 2026-12-27 and 2026-12-28. The campaigns ran on that one only. Each figure in these three tables is the median of five runs, with the lowest and the highest run in brackets; how the bare-metal ratios are made is said below. <!-- number: MEASUREMENTS.md, hosts -->

| One rewind, as its caller sees it | Bare metal | Nested | |
|---|---|---|---|
| 100 pages written, release | 1,033 us (1,016 to 1,138) <!-- number: MEASUREMENTS.md §2 bare, 100 pages, release, The call --> | 1,562 us (1,545 to 1,794) <!-- number: MEASUREMENTS.md §2 nested, 100 pages, release, The call --> | [§2](MEASUREMENTS.md#2-how-long-does-a-rewind-take) |
| 100 pages, copy-back | 654 us (642 to 667) <!-- number: MEASUREMENTS.md §2 bare, 100 pages, copy-back, The call --> | 911 us (880 to 945) <!-- number: MEASUREMENTS.md §2 nested, 100 pages, copy-back, The call --> | §2 |
| 1,000 pages, release | 3,406 us (3,314 to 3,607) <!-- number: MEASUREMENTS.md §2 bare, 1,000 pages, release, The call --> | 4,086 us (4,023 to 4,696) <!-- number: MEASUREMENTS.md §2 nested, 1,000 pages, release, The call --> | §2 |
| 1,000 pages, copy-back | 981 us (902 to 992) <!-- number: MEASUREMENTS.md §2 bare, 1,000 pages, copy-back, The call --> | 1,325 us (1,198 to 1,465) <!-- number: MEASUREMENTS.md §2 nested, 1,000 pages, copy-back, The call --> | §2 |
| 10,000 pages, release | 25,130 us (24,546 to 26,755) <!-- number: MEASUREMENTS.md §2 bare, 10,000 pages, release, The call --> | 23,607 us (23,208 to 24,789) <!-- number: MEASUREMENTS.md §2 nested, 10,000 pages, release, The call --> | §2 |
| 10,000 pages, copy-back | 24,403 us (24,125 to 25,551) <!-- number: MEASUREMENTS.md §2 bare, 10,000 pages, copy-back, The call --> | 23,217 us (22,032 to 24,155) <!-- number: MEASUREMENTS.md §2 nested, 10,000 pages, copy-back, The call --> | §2 |

| Fuzz loop on Valkey, **coverage steering off** | Bare metal: inputs a second | Bare metal: times stock Virtax | Nested: inputs a second | Nested: times stock | |
|---|---|---|---|---|---|
| Stock Virtax v0.1.21, a new machine for each input | 22.0 (21.5 to 23.2), started anew before every run <!-- number: MEASUREMENTS.md §3 bare, stock, 8 at a time, started anew before every single run --> | 1 | 8.4 (7.4 to 8.9) <!-- number: MEASUREMENTS.md §3 nested loop, valkey, stock, Inputs a second --> | 1 | [§3](MEASUREMENTS.md#3-the-fuzz-loop-against-stock-virtax) |
| Rewind, release, one machine | 89.0 (87.5 to 91.3) <!-- number: MEASUREMENTS.md §3 whole loop (bare), valkey, release, 1, Inputs a second --> | 4.0 <!-- number: MEASUREMENTS.md §3 bare, the text about the ratio to quote, release, 1 --> | 18.4 (17.8 to 18.6) <!-- number: MEASUREMENTS.md §3 nested loop, valkey, release, 1, Inputs a second --> | 2.2 (2.1 to 2.4) <!-- number: MEASUREMENTS.md §3 nested loop, valkey, release, 1, To the baseline --> | §3 |
| Rewind, copy-back, one machine | 171.0 (167.1 to 174.9) <!-- number: MEASUREMENTS.md §3 whole loop (bare), valkey, copy-back, 1, Inputs a second --> | 7.8 <!-- number: MEASUREMENTS.md §3 bare, the text about the ratio to quote, copy-back, 1 --> | 46.5 (42.3 to 46.8) <!-- number: MEASUREMENTS.md §3 nested loop, valkey, copy-back, 1, Inputs a second --> | 5.5 (4.8 to 6.3) <!-- number: MEASUREMENTS.md §3 nested loop, valkey, copy-back, 1, To the baseline --> | §3 |
| Rewind, release, four machines | 331.0 (326.1 to 338.3) <!-- number: MEASUREMENTS.md §3 whole loop (bare), valkey, release, 4, Inputs a second --> | 15 <!-- number: MEASUREMENTS.md §3 bare, the text about the ratio to quote, release, 4 --> | 39.7 (38.6 to 40.9) <!-- number: MEASUREMENTS.md §3 nested loop, valkey, release, 4, Inputs a second --> | 4.7 (4.3 to 5.4) <!-- number: MEASUREMENTS.md §3 nested loop, valkey, release, 4, To the baseline --> | §3 |
| Rewind, copy-back, four machines | 650.2 (629.0 to 666.6) <!-- number: MEASUREMENTS.md §3 whole loop (bare), valkey, copy-back, 4, Inputs a second --> | 30 <!-- number: MEASUREMENTS.md §3 bare, the text about the ratio to quote, copy-back, 4 --> | 95.5 (89.7 to 98.6) <!-- number: MEASUREMENTS.md §3 nested loop, valkey, copy-back, 4, Inputs a second --> | 10.9 (10.7 to 12.6) <!-- number: MEASUREMENTS.md §3 nested loop, valkey, copy-back, 4, To the baseline --> | §3 |
| Rewind, release, 64 machines | 2,222.6 (2,186.8 to 2,242.6) <!-- number: MEASUREMENTS.md §3 whole loop (bare), valkey, release, 64, Inputs a second --> | 101 <!-- number: MEASUREMENTS.md §3 bare, the text about the ratio to quote, release, 64 --> | not run |  | §3 |
| Rewind, copy-back, 64 machines | 6,646.9 (6,586.8 to 6,723.2) <!-- number: MEASUREMENTS.md §3 whole loop (bare), valkey, copy-back, 64, Inputs a second --> | 302 <!-- number: MEASUREMENTS.md §3 bare, the text about the ratio to quote, copy-back, 64 --> | not run |  | §3 |

| The public command, some 2 MiB written | Bare metal | Nested | |
|---|---|---|---|
| `vx machine rewind`, the whole command | 10,068 us (9,766 to 10,206) <!-- number: MEASUREMENTS.md §4 bare, the whole command, median --> | 12,741 us (11,558 to 13,312) <!-- number: MEASUREMENTS.md §4 nested, the whole command, median --> | [§4](MEASUREMENTS.md#4-vx-machine-rewind) |
| of it, the machine held still | 4,348 us (4,055 to 4,492) <!-- number: MEASUREMENTS.md §4 bare, held still, median --> | 4,423 us (4,171 to 4,609) <!-- number: MEASUREMENTS.md §4 nested, held still, median --> | §4 |
| `vx machine get`, which does nothing to the machine | 8,319 us (8,210 to 8,364) <!-- number: MEASUREMENTS.md §4 bare, vx machine get, median --> | 10,707 us (10,361 to 11,212) <!-- number: MEASUREMENTS.md §4 nested, vx machine get, median --> | §4 |

How to read them:

- **About a millisecond in the median for 1,000 consecutive pages, the same each time, with copy-back** (bare metal): 981 us (902 to 992). The 99th percentile is 1,323 us, and 1,403 us in the highest run. With release the same pages take 3,406 us. The time grows with the pages written: 10,000 take 24,403 us with copy-back and 25,130 us with release, slightly slower than on the nested host. With copy-back, nothing between 1,000 and 10,000 was measured. <!-- number: MEASUREMENTS.md §2 bare, The call at 1,000 and 10,000 pages, and p99 at 1,000, copy-back -->
- **On a real target it is more than a millisecond.** On Valkey the steps of a rewind add up to 1,370 us with copy-back and 2,462 us with release (sums of a run's medians, bare metal; nested 2,146 and 3,493 us). <!-- number: MEASUREMENTS.md §3 phases, bare and nested, valkey, the rewind, sum of the medians -->
- **A mark is slower than most rewinds:** 17.5 ms (12.4 to 25.0) on bare metal, over 30 machines, and 6.7 ms on the nested host. We did not look into why it is slower on bare metal. <!-- number: MEASUREMENTS.md §2 bare and nested, A mark -->
- **The tail.** On bare metal the 99th percentile of the call is 1.1 to 1.4 times its median. <!-- number: MEASUREMENTS.md §11, the tail is long --> In the worst run it was 35,887 us, where the median of the runs was 24,403 us: 10,000 pages, copy-back. <!-- number: MEASUREMENTS.md §2 bare, 10,000 pages, copy-back, p99 of the call (highest run), and The call --> On the nested host it is about twice the median.
- **Copy-back gains nothing at 10,000 pages.** It keeps 1,500 pages at most and releases the rest.
- **The ratios to stock Virtax are with coverage steering off.** Both sides then take inputs from the same list in the same order, each as far as it gets in 30 s. A real campaign steers by coverage and keeps the inputs that write much. Copy-back then made 68.9 inputs a second on one Valkey machine and release 52.0, only 1.3 times as many (bare metal; nested 30.1 and 19.4, 1.6 times). <!-- number: MEASUREMENTS.md §3 feedback, bare and nested, valkey, 1 machine --> The stock loop takes no feedback, so there is no ratio to it.
- **Most of an input is the machine's own run:** 72% of the mean input on Valkey with release, 63% with copy-back (bare metal; nested 91% and 86%). <!-- number: MEASUREMENTS.md §3 phases, bare and nested, valkey, the machine's own run, of the mean input --> That has the page faults on released pages in it, which copy-back avoids for the pages it keeps. The rest of it no rewind can make faster.
- **The bare-metal ratios are to a stock Virtax that was started anew before every run.** Stock slowed from run to run on this host, starting its control node and worker anew brought it back, and we did not find the cause. It slows within a run too: it starts at 41 to 47 inputs a second and ends at 13 to 17. So the ratio depends on the length of a run, 30 s here. The ratios are our medians over its 22.0 inputs a second, not measured round by round, and the runs behind the 22.0 were not put through our check for a clean host: if it was busy, stock came out too slow, which favours us. <!-- number: MEASUREMENTS.md §3 bare, the text about the ratio to quote -->
- **The rows for 64 machines** say what each side reached at the settings we tried, not how much faster one rewind is. Stock was no faster with 32 inputs at a time than with 8. <!-- number: MEASUREMENTS.md §3 bare, the text under the whole loop -->
- **The baseline** starts a new machine from a point for each input through the public Rust SDK. It gets machines started ahead of time, and disk copies and removals beside the inputs. The two sides differ in more than the rewind. The baseline runs [two or eight inputs at a time](fuzz/bin/bench#L8-L9), and the better of the two counts in each nested round; the 22.0 on bare metal is with eight. One rewound machine runs one. Ours runs on a standalone VMM without a worker. It also gets further down that list, so the mix of inputs is not the same. Of four rewound machines, three have other mutations; of 64, 63.
- [What came out worse than hoped](MEASUREMENTS.md#11-what-is-worse-than-hoped-and-what-is-not-here) has a section of its own.

## How it works

Virtax keeps a machine's memory in a region of its own kernel module: a chain of copy-on-write layers. A write goes to the layer on top, and a read takes the page from the highest layer that has it ([`Chain.zig:14-42`](https://github.com/boxd-sh/virtax/blob/v0.1.21/worker/kernel/zig/Chain.zig#L14-L42)). Rewind uses that, and needs no new call in the module.

```
        running                 mark                    runs on                 rewind

                          ┌──────────────┐        ┌──────────────┐        ┌──────────────┐
                          │ own: empty   │        │ own: A' C'   │        │ own: empty   │
   ┌──────────────┐       ├──────────────┤        ├──────────────┤        ├──────────────┤
   │ own: A B C   │  ──▶  │ frozen: A B C│  ──▶   │ frozen: A B C│  ──▶   │ frozen: A B C│
   └──────────────┘       └──────────────┘        └──────────────┘        └──────────────┘
                          processor, clocks,       the machine sees        A' and C' are given
                          chips and devices        A' B C'                 back; the machine sees
                          are read and kept                                A B C, and the rest of
                                                                           its state is set back
```

**Mark** holds the machine, waits until each device has answered what it was asked, reads the processor, clocks, interrupt chips and devices, and [freezes](https://github.com/boxd-sh/virtax/blob/v0.1.21/worker/kernel/zig/freeze.zig#L9-L25) the memory last. What is written from then on lands in a new layer ([`Vm::marked`](patches/0002-mark-and-rewind.patch#L1457)).

**Rewind** holds the machine again and first looks for anything that cannot be put back ([`fits`](patches/0002-mark-and-rewind.patch#L1534)). Then, on the VM and vCPU that are there, it puts back in this order: the MSRs that changed; the memory; the devices; the interrupt chips; the clocks; the rest of the processor ([`put_back`](patches/0002-mark-and-rewind.patch#L1586)). The MSRs come before the memory because KVM [writes the machine's memory](https://github.com/torvalds/linux/blob/v6.18/arch/x86/kvm/x86.c#L4146) when some of them are set. The machine runs on without the [notice that a resumed machine gets](https://github.com/boxd-sh/virtax/blob/v0.1.21/worker/vmm/src/vm/mod.rs#L1423-L1427).

### Two ways to put a page back

| | Release (the default) | Copy-back |
|---|---|---|
| What happens | The module's `holds` lists the pages of the top layer, and its RELEASE takes them out and [unmaps them](https://github.com/boxd-sh/virtax/blob/v0.1.21/worker/kernel/zig/release.zig#L6-L20). The next access finds the frozen page | A page stays mapped once [4 copy-back rewinds found it written, for the first 1,500 such pages](patches/0004-rewind-copy-back.patch#L135-L136). From then on, if its bytes changed, what it held at the mark is written into it. All others are released |
| What it costs | A page fault for each page the machine writes again | A copy of each kept page in the VMM and one in the module, 5.9 MiB each at most for a machine. A TLB flush in every rewind |
| Good for | A single rewind; anything that reads the top layer next | A loop that writes the same pages each time |

Copy-back is asked for with each rewind (`RewindRequest.copy_back`).

**Why it flushes.** A release unmaps the page, and KVM's notifier then flushes the TLB ([`kvm_main.c:638`](https://github.com/torvalds/linux/blob/v6.18/virt/kvm/kvm_main.c#L638-L639)). A copy unmaps nothing. If one of the copied pages is a page table, the processor could go on with a translation from after the mark, and no hash would show it. So every such rewind [has KVM flush](patches/0004-rewind-copy-back.patch#L86), by a change of CR4.PGE ([`x86.c:12319`](https://github.com/torvalds/linux/blob/v6.18/arch/x86/kvm/x86.c#L12319), [`12361`](https://github.com/torvalds/linux/blob/v6.18/arch/x86/kvm/x86.c#L12361-L12364)). That is how Linux 6.18 does it, not something the KVM API promises. That a missing flush breaks a guest is read from the source. We have not seen it happen: with the flush left out, no guest on either host found a stale translation in 2,000 rewinds of each of four settings, and only KVM's own counter told the two apart ([§7](MEASUREMENTS.md#7-what-the-tlb-flush-is-for)). <!-- number: MEASUREMENTS.md §7 bare and nested, rows without the flush -->

### The state, row by row

A rewind restores each row or refuses, but for the two that say otherwise: the balloon's counter, and a vsock stream opened since the mark. This is for AMD: on Intel the registers did not come back exact ([limits](#limits)). Paths are in `worker/vmm/src/vm/` of v0.1.21 unless they say more.

| State | Where Virtax has it | What a rewind does |
|---|---|---|
| Memory, every region | [`worker/kernel/zig/release.zig:6`](https://github.com/boxd-sh/virtax/blob/v0.1.21/worker/kernel/zig/release.zig#L6-L20) | [Restored](patches/0002-mark-and-rewind.patch#L1079) |
| Registers, FPU and extended state, debug registers, local APIC, pending events, run state | [`arch/x86_64/state.rs:123`](https://github.com/boxd-sh/virtax/blob/v0.1.21/worker/vmm/src/vm/arch/x86_64/state.rs#L123-L177) | [Restored](patches/0002-mark-and-rewind.patch#L430) |
| MSRs | the same | [Restored](patches/0002-mark-and-rewind.patch#L411), with [some that KVM does not list](patches/0002-mark-and-rewind.patch#L269). Refused if DE_CFG, VM_CR or a last-branch record changed, which KVM does not take back, or not always |
| TSC | the same | [Restored by its offset](patches/0002-mark-and-rewind.patch#L507), not by a write of the MSR |
| KVM clock, both PICs, I/O APIC | [`arch/x86_64/state.rs:307`](https://github.com/boxd-sh/virtax/blob/v0.1.21/worker/vmm/src/vm/arch/x86_64/state.rs#L307-L326) | [Restored](patches/0002-mark-and-rewind.patch#L462). The clock is set within a [20 us window](patches/0002-mark-and-rewind.patch#L302) of the host's |
| Virtio transport: features, status, queues, positions | [`virtio/mod.rs:278`](https://github.com/boxd-sh/virtax/blob/v0.1.21/worker/vmm/src/vm/virtio/mod.rs#L278-L314) | [Restored](patches/0002-mark-and-rewind.patch#L1708) |
| MSI-X table, enable, mask, pending | [`interrupts.rs:164`](https://github.com/boxd-sh/virtax/blob/v0.1.21/worker/vmm/src/vm/interrupts.rs#L164-L169) | Restored with the transport |
| Balloon | [`virtio/balloon.rs`](https://github.com/boxd-sh/virtax/blob/v0.1.21/worker/vmm/src/vm/virtio/balloon.rs#L22-L29) | Queues restored. Its counter is a statistic of the host's and goes on |
| Vsock | [`virtio/vsock/connections.rs:155`](https://github.com/boxd-sh/virtax/blob/v0.1.21/worker/vmm/src/vm/virtio/vsock/connections.rs#L155-L161) | The mark is refused with a stream open. A stream opened since [ends on the host's side](patches/0002-mark-and-rewind.patch#L1922) |
| Serial port, RTC index, PCI address | [`serial.rs:41`](https://github.com/boxd-sh/virtax/blob/v0.1.21/worker/vmm/src/vm/serial.rs#L41-L64) | [Restored](patches/0002-mark-and-rewind.patch#L1644) |
| Virtio-mem | [`virtio/mem.rs:88`](https://github.com/boxd-sh/virtax/blob/v0.1.21/worker/vmm/src/vm/virtio/mem.rs#L88-L94) | Refused if the memory was resized since |
| Hotplug events not read yet | [`hotplug.rs:23`](https://github.com/boxd-sh/virtax/blob/v0.1.21/worker/vmm/src/vm/hotplug.rs#L23-L29) | Refused if changed since |
| Disks | [`virtio/vhost_user.rs:584`](https://github.com/boxd-sh/virtax/blob/v0.1.21/worker/vmm/src/vm/virtio/vhost_user.rs#L584) | [Refused](patches/0002-mark-and-rewind.patch#L1138) if a disk was asked for anything since, a read too. So what is on it is untouched |
| Net | [`virtio/net.rs:55`](https://github.com/boxd-sh/virtax/blob/v0.1.21/worker/vmm/src/vm/virtio/net.rs#L55-L63) | Refused: what was sent cannot be taken back |

## The proof

**The oracle.** [`Vm::oracle`](patches/0002-mark-and-rewind.patch#L1255) takes a SHA-256 each of the memory (every page, read through the VMM's own mapping), the processor, the TSC, the interrupt chips with the KVM clock, and the devices. A rewind is exact when all five are the mark's. A hash of its own for each class says which class is wrong.

**What it leaves out**, because it is the host's and not the machine's: the MSRs that count on while the machine is held ([the TSC, hashed by itself, and Hyper-V's two clocks](patches/0002-mark-and-rewind.patch#L309)), and the flags and host times that KVM hands out beside its clock. The KVM clock counts as equal when the mark's value lies within what the reads around it leave open, at most twice the 20 us window.

**What no hash sees:** the TLB (above), and what is under way inside KVM (see [limits](#limits)).

**The negative controls.** An oracle that always says "equal" proves nothing. So a build for tests can leave one part out of every rewind, and the check fails unless that is told, in the right class ([`rewind/controls`](rewind/controls)). There are 14:

| Left out | What has to tell |
|---|---|
| All memory; one written page; a kept page not copied; a kept page copied from a later run | the memory hash |
| The processor | the processor hash |
| The TSC | the TSC hash |
| The KVM clock; the interrupt chips | the chips hash |
| All devices; MSI-X; vsock; balloon; serial port, RTC index and PCI address | the devices hash |
| The TLB flush | KVM's own count of flushes, as no hash can |

**What it is run on** ([`rewind/check`](rewind/check)): a loop of 1,000 rewinds; a guest with processes, timers and memory at work; 100 machines each marked at a random moment; every device changed and put back; 22 of the refusals below; a rewind that fails half way; and [what kept pages mean for all else](rewind/src/kept.rs) after copy-back. That last one finds a rewind that gives every page back exact and a second mark refused. It freezes the memory as a fork does, makes a second region over the layers, and finds the same bytes in it; no forked machine is started. A machine woken from its state by another VMM is then marked and copied back, exactly.

The results, the same on bare metal and on the nested host ([§1](MEASUREMENTS.md#1-is-a-rewind-exact), which marked 20 machines at a random moment, not 100):

| | Release | Copy-back |
|---|---|---|
| The loop | 1,000 of 1,000 exact <!-- number: MEASUREMENTS.md §1 bare and nested, loop, release --> | 1,000 of 1,000 exact <!-- number: MEASUREMENTS.md §1 bare and nested, loop, copy-back --> |
| The guest at work | 1,000 of 1,000 exact <!-- number: MEASUREMENTS.md §1 bare and nested, working, release --> | 1,000 of 1,000 exact <!-- number: MEASUREMENTS.md §1 bare and nested, working, copy-back --> |
| Marks at a random moment | 40 of 40 exact <!-- number: MEASUREMENTS.md §1 bare and nested, marks at a random moment, release --> | 240 of 240 exact <!-- number: MEASUREMENTS.md §1 bare and nested, marks at a random moment, copy-back --> |
| Devices | 20 of 20 exact <!-- number: MEASUREMENTS.md §1 bare and nested, devices, release --> | 20 of 20 exact <!-- number: MEASUREMENTS.md §1 bare and nested, devices, copy-back --> |
| 22 refusals; a rewind that fails half way; the 14 controls | passed <!-- number: MEASUREMENTS.md §1 bare and nested, refusals, torn, controls, release --> | passed <!-- number: MEASUREMENTS.md §1 bare and nested, refusals, torn, controls, copy-back --> |
| What kept pages mean for all else | | passed <!-- number: MEASUREMENTS.md §1 bare and nested, after copy-back --> |

**In the fuzz loop** the oracle looks at one rewind in 1,000 unless told otherwise, and a mismatch ends the campaign and keeps the inputs. Our campaigns, with copy-back, ran 1,159,452 executions. The oracle looked at 1,111 of the rewinds, and all 1,111 were exact (nested, [§9](MEASUREMENTS.md#9-campaigns)). <!-- number: MEASUREMENTS.md §9 nested, all: Executions, and Rewinds looked at that were exact --> It did not look at the others.

**The refusals.** A refused rewind changes nothing, and in a build for tests the oracle is asked whether that is so. 24 refusals were brought about on a machine: 22 by `rewind/check`, and the two for memory put away by `rewind/run put-away`, which needs the host to itself, was run on the nested host only and is not in the table above. 3 were seen in a unit test only, and 9 never.

<details>
<summary>All of the VMM's</summary>

- **On a machine, at the mark (13):** two processors; a net; started by firmware; memory that is not the host module's; asynchronous page faults on; a processor timer that counts by itself; a TSC of another rate; a device that needs a reset; a kernel ready to run machines of its own (EFER.SVME); an open stream; a mark after a rewind; memory put away; a freeze that failed, by one mark too many.
- **On a machine, at the rewind (11):** no mark; EFER.SVME set since; DE_CFG changed; a last-branch record changed; coverage asked for outside the memory; memory resized; a net plugged in; a disk used; memory frozen by a snapshot or a fork; a hotplug event not read yet; memory put away.
- **In a unit test only (3):** a shadow stack; CR4.VMXE, which takes an Intel processor; vsock packets still owed to the machine.
- **Never run (9):** a storage server lost, at the mark; the same at the rewind; a disk whose size changed; a device that has requests to answer for 100 ms; VM_CR changed; [the number of MSRs that can be read](patches/0002-mark-and-rewind.patch#L334) changed; a host too busy, at the mark, to read its clocks within the window; memory that is not one region of the module's; [a host module of ABI 1](patches/0002-mark-and-rewind.patch#L1046).

A host that is too busy when the clocks are set back is no refusal: the rewind has begun, and it fails half way.

The worker adds refusals of its own ([0040](patches/0040-worker-mark-and-rewind.patch#L557)): the machine is not on this worker or is on its way to another; the worker cannot follow the cluster; the machine does not run, or is not to run on. At the mark also: its init has not begun its command yet; its memory layers are not known; it has 48 of them. See [limits](#limits).

</details>

A rewind that fails after it began to change the machine leaves one that can only be stopped: resume and save are refused ([`torn`](patches/0002-mark-and-rewind.patch#L881)). That was run too.

## What it unlocks

**A fuzz loop** ([`fuzz/`](fuzz/)). One machine is marked when its target is ready. Each input is written into its memory, runs, and is undone by a rewind, together with all it did to the target and to the guest's kernel. The guest speaks to the host through [one I/O port](patches/0001-harness-port-and-wait.patch#L81), with no network device. There are two targets: Valkey 9.2.2 with 100,000 keys loaded, and Virtax's own host module, loaded inside a guest. [The fuzzer's core](fuzz/core/) is written by hand and has no dependencies.

**`vx machine mark` and `vx machine rewind`** ([0040](patches/0040-worker-mark-and-rewind.patch), [0041](patches/0041-control-mark-and-rewind.patch), [0042](patches/0042-sdk-and-vx-mark-and-rewind.patch)). The same two orders for a machine of a real worker, through the control API, the worker, the Rust SDK and the CLI. The machine is created with the label `rewind=true`, which starts its kernel with `no-kvmapf`. A shell on `vx machine console` stays open through a rewind. Nothing under Virtax's `cluster/` is changed, so its rules version is as it was.

**Points as corpus** ([`fuzz/points/`](fuzz/points/)). A crash found on a cluster is kept as a Virtax point: the instant before the input, with the input in it. `fuzz open` starts a machine from it, delivers the input and holds the target at the crash; stock v0.1.21 can open one too. Several machines from one point share a corpus. **A negative result:** we also let a rule pick deep states and started campaigns there. In each of 4 rounds such a campaign reached edges that the one from the base point did not, but fewer than another campaign from the base with other random numbers did (nested, [§10](MEASUREMENTS.md#10-earlier-runs-of-the-fuzzer)). So we claim nothing for it. <!-- number: MEASUREMENTS.md §10 earlier states, 0 of 4 rounds -->

**Backtracking** ([`harness/amb/`](harness/amb/)). A guest program calls `guess(n)` and `fail()`, and becomes a search. The machine is marked at the first guess. Each `fail` puts the whole machine back there, files and processes too, and **the way to the latest guess is run again with the same answers, not restored**. So it is right only for a program that asks the same questions when it is given the same answers. The host ends the search when a repeated guess asks for another `n`, or when the program fails or ends on the way; any other difference goes unseen. A way has [at most 64 guesses](harness/amb/src/search.rs#L20).

A mark for each guess would avoid the repetition, and is future work. The module cannot do it with its layers: RELEASE takes pages from the top layer only ([`release.zig:12`](https://github.com/boxd-sh/virtax/blob/v0.1.21/worker/kernel/zig/release.zig#L12)), and no call takes a frozen layer off a live chain; a merge [keeps its pages](https://github.com/boxd-sh/virtax/blob/v0.1.21/worker/kernel/zig/merge.zig#L23-L28).

**The dirty-page view** ([`view/`](view/)). A rewind knows which pages were written. The view draws them over the machine's memory and says whose they were at the mark: the target's, by region, the kernel's, or unknown, which is always shown. [Three pictures](view/pictures/) are in the repository. It works in release mode only.

## What was found

We planted one bug in a copy of each target, to see whether the fuzzer finds a bug at all: [one in Valkey](targets/valkey/planted.patch), [one in the host module](targets/module/planted.patch). It found both from the seeds: the one in the module in 8 of 8 campaigns, and the one in Valkey in 1 of 26, so that one cannot be counted on (nested, on 2026-12-27, before the final build, [§10](MEASUREMENTS.md#10-earlier-runs-of-the-fuzzer)). <!-- number: MEASUREMENTS.md §10 earlier planted, Campaigns that found it -->

These are bugs that we put there. They say nothing about Valkey or Virtax.

The oracle also found a fault of ours, on a machine marked at a random moment. The mark had caught the balloon device after it answered a request and before it asked to be told of the next; the oracle's own second look then let it do so, and one word of memory differed after each rewind. The order of the steps is changed in the patches here.

One bug in Virtax was found during this work, and was reported privately to its maintainers on 2026-12-28. It is not described here until they have fixed it or agreed.

## Reading path

Five places, in this order, carry the mechanism.

1. [`patches/0002`, `vm/rewind.rs`](patches/0002-mark-and-rewind.patch#L1457): the mark, the refusals and the order in which a machine is put back.
2. [`patches/0002`, `vm/arch/x86_64/live.rs`](patches/0002-mark-and-rewind.patch#L245): the processor and the clocks on a vCPU that has already run, and what KVM does not take back.
3. [`patches/0003`](patches/0003-rewind-test-controls.patch) and [`rewind/controls`](rewind/controls): what each negative control leaves out, and what has to notice.
4. [`patches/0004`](patches/0004-rewind-copy-back.patch#L172): copy-back, and the flush it depends on.
5. [`patches/0040`, `work/rewind.rs`](patches/0040-worker-mark-and-rewind.patch#L582): the same under a real worker, which has to know of the new memory layer.

## How to run it

You need an x86-64 host with an AMD processor, Ubuntu 24.04, Linux 6.17 or later, `/dev/kvm`, `sudo` without a password, and 32 GiB free. With less free than 20 GiB or 2% of the disk, whichever is more, [Virtax's storage server holds disk writes back](https://github.com/boxd-sh/virtax/blob/v0.1.21/worker/storage/src/vhost/room.rs#L46-L57). Use a machine you can throw away: this installs Virtax and never takes it out, and the tests load machines of their own. No test machine has a network device.

All of it takes about 1.5 hours, 2 with `rewind/check` in the other mode too, and 20 GiB of disk. The times here are guidance, not measurements: seen once, on a clean virtual machine with 8 processors. The host-module target in step 3, and nothing else, needs `docker`, usable without `sudo`.

**1. The host, and Virtax with the patches**

```sh
git clone https://github.com/BashaarJavaid/rewind && cd rewind
ci/setup-host.sh                        # upstream's toolchain, and stock Virtax v0.1.21 as a one-server cluster
. ~/cluster/env                         # again in every new shell, then `cd` to work/run: cargo, and the API's address and key
git clone -q --depth 1 --branch v0.1.21 https://github.com/boxd-sh/virtax work/run
patches/apply.sh work/run
cp -r rewind fuzz harness targets view work/run/
mkdir work/run/ci && cp -r ci/measure work/run/ci/
cp ci/setup-host.sh ~/
cd work/run                             # everything below runs from here
worker/vmm/try/guest ~/virtax-try       # a small guest, by upstream's own script
vx disk from-image docker.io/library/alpine:3.22 --name boot --json | jq -r .id >~/boot.disk
vx disk wait "$(cat ~/boot.disk)"       # for the machines of steps 3 and 4
```

**2. The proof**

```sh
rewind/run cycle --pages 1000 --rewinds 1000 --hash     # one machine; wants "1000/1000 exact", on AMD; first builds for 3 minutes and prints nothing
# The first control builds a VMM within its 300 s. A slower host may not manage, and says "NOT TOLD" for that alone: run it again.
rewind/controls                                         # wants "every control was told"
rewind/check                                            # all suites, expected to pass on AMD; 25 minutes, and each prints as it ends; COPY_BACK=1 for the other mode
```

**3. The fuzz loop**

```sh
# From the repository and not from work/run: it builds harness/ where it is, and cargo refuses that inside of Virtax's
# workspace, of which harness/ is no member. The other commands build copies outside, or crates with a workspace of their own.
# It is good if it ends with "valkey: built 9.2.2"; "googletest not found" on the way is harmless, here and in build-stock.
(cd ../.. && targets/valkey/build ~/targets/valkey)
cargo build --release --package virtax-vmm
# --dir is a new directory each time; it belongs to root, so remove an old one with sudo. The oracle looks at 1 rewind in 1000; with --check 1, at all.
fuzz/bin/run rewind ~/targets/valkey /usr/share/virtax/guest/bzImage \
    --dir ~/campaign --seeds targets/valkey/seeds --seconds 60          # --copy-back for the other mode
fuzz/bin/build-stock ~/targets/valkey-stock
# against stock Virtax, with coverage steering off; 16 minutes
fuzz/bin/bench ~/targets/valkey ~/targets/valkey-stock /usr/share/virtax/guest/bzImage targets/valkey/seeds
fuzz/bin/check                          # the fuzzer's own proof: a crash, a hang and a panic put back, and its controls
```

Virtax's host module as the target, and then a copy of it with [a bug we planted](targets/module/planted.patch), which the last line finds from the seeds:

```sh
(cd ../.. && targets/kernel/build work/run ~/targets/module)            # needs docker; 7 minutes
fuzz/bin/run rewind ~/targets/module ~/targets/module/bzImage --dir ~/campaign-module --seeds targets/module/seeds --seconds 60
mkdir -p ~/targets/module-planted
(cd ../.. && targets/module/build work/run ~/targets/module/linux-6.18.66 ~/targets/module-planted planted)
fuzz/bin/run rewind ~/targets/module-planted ~/targets/module/bzImage --dir ~/campaign-planted --seeds targets/module/seeds --seconds 480 --until-crash
```

**4. `vx machine rewind`.** This puts the patched worker, control node and VMM in place of the installed ones, measures, and puts the release's back.

```sh
./setup --go-modules
ci/measure/build programs ~/programs
ci/measure/public ~/programs
```

The same by hand, once `ci/measure/public` ran to its end: that run keeps the release's worker and control node, which the last line here puts back.

```sh
# Paste it as one block. If your terminal has no bracketed paste, go line by line: sudo swallows what is pasted after it.
# If it prints "the worker is not serving", stop: the pasted lines after it still run, but what they print does not count.
for unit in worker control; do
    sudo systemctl stop virtax-$unit
    sudo install -m 755 ~/programs/virtax-$unit /usr/local/bin/virtax-$unit
    sudo systemctl start virtax-$unit
done
until vx machine list >/dev/null 2>&1; do sleep 1; done
~/setup-host.sh vmm ~/programs/virtax-vmm
# The worker opens its DNS socket, port 53, in the last step of its start. `vx node list` can say "alive" with no worker running.
timeout 60 sh -c 'until sudo ss -ltnpH "sport = :53" | grep -q "pid=$(systemctl show -p MainPID --value virtax-worker),"; do sleep 1; done' || { echo "the worker is not serving: see systemctl status virtax-worker" >&2; false; }
disk=$(vx disk copy "$(cat ~/boot.disk)" --json | jq -r .id) && vx disk wait $disk
machine=$(vx machine create $disk --label rewind=true --wait --json -- sleep infinity | jq -r .id)
# Nothing may use the disk after the mark: what will run is read first, and the root is made read-only.
vx machine exec $machine -- sh -c 'sync; mount -o remount,ro /; cat /bin/busybox /lib/* >/dev/null 2>&1'
sleep 1                                                 # a mark is refused for a moment after an exec
~/programs/vx machine mark $machine --hash
~/programs/vx machine rewind $machine --hash            # the five hashes are the mark's
vx machine stop $machine --wait                         # the VMM is not swapped while a machine runs
vx machine remove $machine --disks all
ci/measure/public restore                               # stock Virtax again, not a host without Virtax
```

**5. The rest**

```sh
harness/amb/run check                                   # guess and fail, and what is refused
view/run check                                          # the page view against a program that writes a known number of pages
mkdir -p ~/pictures && TARGET=~/targets/valkey view/run show --request "SET greeting hello" --out ~/pictures
# Points as corpus: with step 4's patched programs in place (by hand, down to `timeout 60`). About 8 minutes.
(cd ../.. && targets/valkey/build ~/targets/valkey-planted planted)
fuzz/points/fuzz build && fuzz/points/scenario ~/targets/valkey-planted
ci/measure/public restore
```

The first lines of each script say what else it takes. [CI](.github/workflows/ci.yml) runs on each push to `main`: the fuzzer core's formatting, lints and tests; then, on a hosted runner, an install of stock Virtax, a build of the patched VMM, one machine on that VMM under the stock worker, and upstream's own `frozen.rs` test on it. It does not run the rewind suites, so nothing in CI shows that a rewind is exact.

## What is new

**Everything in this repository was made during the hackathon.** The first commit is of 2026-12-26, and the history shows the rest.

Not ours, and used as it is:

- Virtax v0.1.21: the VMM, the host module, the worker, the control plane, the SDK. Our changes to it are the ten files in `patches/`, and `targets/module/planted.patch`, which plants a bug in a copy of the host module. One file of ours, `rewind/src/standalone.rs`, follows one of its tests.
- Valkey 9.2.2 and Linux 6.18.66, fetched and built as targets.
- Rust crates, all of them ones that Virtax's own `Cargo.lock` pins, in the same versions.

**New in Virtax:** Mark and Rewind on a live machine, in the VMM and through the public API; and a batched release in the host module ([0021](patches/0021-module-batched-release.patch)), which is an option. For 1,000 pages that follow each other it took the release from 2,618 to 899 us (bare metal, [§8](MEASUREMENTS.md#8-the-modules-batched-release); nested, from 2,803 to 1,189). <!-- number: MEASUREMENTS.md §8 bare and nested, 1,000 pages, stock and batched, Release, and copy --> Pages that each lie alone get slower by it, by 3 to 15% in an earlier run whose log was not kept (nested, §8). <!-- number: MEASUREMENTS.md §8, the text above the tables --> Everything else here works with the release's own module, and is measured with it.

**Not a new idea:** resetting a virtual machine quickly in order to fuzz it. [Nyx](https://www.usenix.org/conference/usenixsecurity21/presentation/schumilo) and [Nyx-Net](https://arxiv.org/abs/2111.03013), [Snapchange](https://github.com/awslabs/snapchange) and [syzkaller's snapshot mode](https://github.com/google/syzkaller/blob/master/executor/snapshot.h) do it. Backtracking by snapshots, N queens included, is from [Bugnion, Chipounov and Candea, HotOS 2013](https://www.usenix.org/conference/hotos13/session/bugnion). boxd [restores a checkpoint](https://docs.boxd.sh/how-it-works/checkpoints) of a machine in its cloud in place, with its disk, which we do not put back; its documentation calls that "a reboot into the captured state", and open connections drop. What differs here is where and how it happens: inside the VMM of a platform that runs machines for other purposes, on the layers that its memory has already, under its own worker and API, and with its points as the corpus.

## Limits

**What a machine has to be**

- One vCPU, with no room to grow; x86-64, AMD; started by a kernel and not by firmware; memory in Virtax's host module; no network device; `no-kvmapf` on the kernel's command line.
- Everything is pinned to Virtax v0.1.21.
- **Supported on AMD only,** and measured on two AMD EPYC hosts, one of them bare metal. In a short nested trial on one Intel host (Linux 7.0, 2026-12-28), the oracle reported the processor as different after every rewind it looked at. In the one rewind we compared field by field, the only difference was the "accessed" bit of four unused data segments (DS, ES, FS, GS), which [KVM sets itself on Intel](https://github.com/torvalds/linux/blob/v7.0/arch/x86/kvm/vmx/vmx.c#L3816-L3828) when [the registers are written back](patches/0002-mark-and-rewind.patch#L433). By our reading of Intel's manual and KVM that bit has no meaning for an unused segment, but we did not test that, and the mismatch would hide any other in the processor's state. So we claim no exact rewind on Intel, and nothing refuses a rewind for being on Intel. The last-branch stack and the SGX key hash are neither restored nor noticed there.
- Refused as well: more than one vCPU, a machine that uses a shadow stack or is ready to run machines of its own, a processor timer that counts by itself, a TSC of another rate than the host's, a device that needs a reset, an open vsock stream, and, since the mark, resized memory, a device plugged in, a disk used, or a snapshot or fork. [The whole list](#the-proof) says which of these were run.
- **Not run on bare metal:** the fuzzer's campaigns, its own check (`fuzz/bin/check`), the planted bugs, and points as corpus; the backtracking calls; the check of the page view, whose cost alone was measured; the suites for memory that was put away and for the patched host module; the host-module target's loop with coverage steering. Arm was not run at all, and a machine with two processors only to see it refused.
- Arm is not supported: the VMM answers a mark there with ["not on this processor"](patches/0002-mark-and-rewind.patch#L219).

**What does not come back**

- Packets sent, characters printed on the console, and the host's time. The machine's own clocks do go back, but its CMOS clock answers with [the host's time](https://github.com/boxd-sh/virtax/blob/v0.1.21/worker/vmm/src/vm/arch/x86_64/legacy.rs#L145), so a program that reads that one can tell.
- Disks. Any use of a disk after the mark refuses the rewind. Work has to be on tmpfs, and programs have to be loaded before the mark. A queue used exactly 65,536 times since the mark would look unused, as its positions have 16 bits.
- It is not deterministic replay. The machine is at the same instant again; what happens next can differ.

**What is not noticed**

- KVM can hold a vCPU in a halt of its own while the host brings back a page ([`x86.c:13861`](https://github.com/torvalds/linux/blob/v6.18/arch/x86/kvm/x86.c#L13861-L13870)). No KVM call shows that, so neither the rewind nor the oracle sees one under way. By our reading it takes a page that the host has to bring back. Not shown either way.
- An interrupt message for which KVM finds no single processor at once, such as a broadcast, goes through a kernel worker and [is not waited for](https://github.com/torvalds/linux/blob/v6.18/virt/kvm/eventfd.c#L220-L224).
- Shadow paging (`ept=0`, `npt=0`) is not checked for.

**Marks**

- A machine has one mark. Once it was put back, it keeps that mark, and a new one is refused.
- Each mark adds a memory layer, and [the module takes 64](https://github.com/boxd-sh/virtax/blob/v0.1.21/worker/kernel/zig/abi.zig#L3). Rewinds add none.
- A mark takes longer than a rewind of few pages: 17.5 ms (12.4 to 25.0) over 30 machines on bare metal ([§2](MEASUREMENTS.md#2-how-long-does-a-rewind-take)). <!-- number: MEASUREMENTS.md §2 bare, A mark -->
- A mark ends the connection that the VMM keeps to the guest's init between calls. The next call opens it again.
- When the host module has put pages away that were written since the mark, the rewind is refused until they are back.

**Copy-back**

- It helps with inputs that write few pages beyond the kept ones. The first 1,500 pages to qualify stay kept until the machine ends. Neither constant was tuned.
- Up to 1,500 more pages stay in the machine's top layer, for a capture to save or for the module to put away.
- If the module cannot read back a frozen page that it put away, just as the VMM copies it, the VMM ends, where it should report a failed rewind. The machine is lost either way. This is read, not run.
- The pages a rewind reports are then the kept ones whose bytes changed, and all others that were written. A rewind that releases, after ones that copied back, [lists the kept pages too](patches/0004-rewind-copy-back.patch#L47-L50), written since or not.

**`vx machine mark` and `rewind`**

1. They need the patched worker, control node, VMM and `vx`, and an `oci` machine made with the label `rewind=true`. On an `efi` machine the label does nothing, and nothing says so until the mark is refused.
2. Any use of a disk after the mark refuses the rewind.
3. A running `vx machine exec` refuses the mark, and one begun after the mark is cut off by the rewind. A console survives, but what was typed on it after the mark and not read yet is lost.
4. Once put back, a machine keeps that mark until it has a new VMM (stop and start, or hibernate and wake) or restarts from inside.
5. A stop, a hibernation, a move, a restart from inside, a capture or a fork ends the mark. `vx machine get` does not show whether there is one.
6. The worker stops marking at [48 layers](patches/0040-worker-mark-and-rewind.patch#L514), so that a capture still has room. A machine started from a point with that many cannot be marked.
7. What the guest's init was told since the mark, it is told again after the rewind, and each telling writes the machine's `files` again. If those lie on a disk that is a use of it, and the next rewind is refused. On a read-only root the telling fails, and nothing says so.
8. If the machine's command ends after the mark, the machine stops, and a rewind is refused. For a short time a rewind can still say "back" before the machine stops.
9. Moves between workers were not run: each of our clusters had one host.
10. Only the Rust SDK and `vx` have the calls. The Python and TypeScript SDKs do not.
11. The worker [always asks for a release](patches/0040-worker-mark-and-rewind.patch#L628-L631), so no copy-back number here applies to it.

**The fuzzer**

- The oracle looks at a sample of the rewinds. Damage that a later rewind undoes is seen only if that input was the one looked at.
- The host module is fuzzed with one processor, built with KASAN and KCOV and with no KVM above it. Races between processors are out of reach, and what it does outside of the calling task is not in the coverage.
- Valkey is built without Lua and TLS, no module is loaded, and its administrator and cluster commands are left out.
- Fuzzing from a point on another worker was not run.

## Licences

| Part | Licence |
|---|---|
| Our own code | Apache-2.0 |
| Patches to the VMM, the worker and the control node, the tests that go with them, and `rewind/src/standalone.rs` | PolyForm Noncommercial 1.0.0 with the Virtax Small Company Exception, as the files they change |
| Patches to the control API, the Rust SDK and `vx` | Apache-2.0, as the files they change |
| Patches to the host kernel module: `patches/0021` and `targets/module/planted.patch` | GPL-2.0-only |
| The planted bug in Valkey | BSD-3-Clause |

[LICENSE](LICENSE) names the files, [REUSE.toml](REUSE.toml) says the same for tools, [NOTICE](NOTICE) has the notices and what is fetched when something is built, and [LICENSES/](LICENSES/) has the texts.

Required Notice: Copyright (c) 2026 Azin Tech Operating Company B.V.
