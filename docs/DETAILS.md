# Details

What [README.md](../README.md) leaves out: how Rewind works, what it was tested on, and every limit we know of.

**Contents:** [how it works](#how-it-works) · [the proof](#the-proof) · [reading the numbers](#reading-the-numbers) · [what it unlocks](#what-it-unlocks) · [what was found](#what-was-found) · [reading path](#reading-path) · [what is ours](#what-is-ours-and-what-is-not) · [limits](#limits) · [licences](#licences)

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

**Mark** holds the machine once its processor has [no access to an emulated device left to finish](../patches/0007-rewind-guards.patch#L140-L144), waits until each device has answered what it was asked, has KVM [set the special registers to what they read](../patches/0005-intel-segments.patch#L36) (for [Intel](#limits)), reads the processor, clocks, interrupt chips and devices, and [freezes](https://github.com/boxd-sh/virtax/blob/v0.1.21/worker/kernel/zig/freeze.zig#L9-L25) the memory last. What is written from then on lands in a new layer ([`Vm::marked`](../patches/0002-mark-and-rewind.patch#L1457)).

**Rewind** holds the machine again, in the same way, and first looks for anything that cannot be put back ([`fits`](../patches/0002-mark-and-rewind.patch#L1534)). Then, on the VM and vCPU that are there, it puts back in this order: the MSRs that changed; the memory; the devices; the interrupt chips; the clocks; the rest of the processor ([`put_back`](../patches/0002-mark-and-rewind.patch#L1586)). The MSRs come before the memory because KVM [writes the machine's memory](https://github.com/torvalds/linux/blob/v6.18/arch/x86/kvm/x86.c#L4146) when some of them are set. The machine runs on without the [notice that a resumed machine gets](https://github.com/boxd-sh/virtax/blob/v0.1.21/worker/vmm/src/vm/mod.rs#L1423-L1427).

### Two ways to put a page back

| | Release (the default) | Copy-back |
|---|---|---|
| What happens | The module's `holds` lists the pages of the top layer, and its RELEASE takes them out and [unmaps them](https://github.com/boxd-sh/virtax/blob/v0.1.21/worker/kernel/zig/release.zig#L6-L20). The next access finds the frozen page | A page stays mapped once [4 copy-back rewinds found it written, for the first 1,500 such pages](../patches/0004-rewind-copy-back.patch#L135-L136). From then on, if its bytes changed, what it held at the mark is written into it. All others are released |
| What it costs | A page fault for each page the machine writes again | A copy of each kept page in the VMM and one in the module, 5.9 MiB each at most for a machine. A TLB flush in every rewind |
| Good for | A single rewind; anything that reads the top layer next | A loop that writes the same pages each time |

Copy-back is asked for with each rewind (`RewindRequest.copy_back`).

**Why it flushes.** A release unmaps the page, and KVM's notifier then flushes the TLB ([`kvm_main.c:638`](https://github.com/torvalds/linux/blob/v6.18/virt/kvm/kvm_main.c#L638-L639)). A copy unmaps nothing. If one of the copied pages is a page table, the processor could go on with a translation from after the mark, and no hash would show it. So every such rewind [has KVM flush](../patches/0004-rewind-copy-back.patch#L86), by a change of CR4.PGE ([`x86.c:12319`](https://github.com/torvalds/linux/blob/v6.18/arch/x86/kvm/x86.c#L12319), [`12361`](https://github.com/torvalds/linux/blob/v6.18/arch/x86/kvm/x86.c#L12361-L12364)). That is how Linux 6.18 does it, not something the KVM API promises. On bare-metal AMD (2026-12-28 and 29) a guest found its memory torn in one of eight runs without the flush, with the machine free to move, after 1,582 of 2,000 rewinds; in none of eight with it. On the nested AMD host none of four without it had a fault, and only KVM's own counter showed it ([§7](../MEASUREMENTS.md#7-what-the-tlb-flush-is-for)). <!-- number: MEASUREMENTS.md §7 metal, bare and nested --> On a nested Intel host it showed more often, there with the machine kept on one processor: 3 of 5 runs without the flush ended with the guest's memory torn, and none of 5 with it ([§12](../MEASUREMENTS.md#12-on-an-intel-host-nested)). <!-- number: MEASUREMENTS.md §12, a guest that breaks -->

### The state, row by row

A rewind restores each row or refuses, but for the two that say otherwise: the balloon's counter, and a vsock stream opened since the mark. Measured on AMD; on Intel, exact on one nested host and, in the loop test alone, on a second ([limits](#limits)). Paths are in `worker/vmm/src/vm/` of v0.1.21 unless they say more.

| State | Where Virtax has it | What a rewind does |
|---|---|---|
| Memory, every region | [`worker/kernel/zig/release.zig:6`](https://github.com/boxd-sh/virtax/blob/v0.1.21/worker/kernel/zig/release.zig#L6-L20) | [Restored](../patches/0002-mark-and-rewind.patch#L1079) |
| Registers, FPU and extended state, debug registers, local APIC, pending events, run state | [`arch/x86_64/state.rs:123`](https://github.com/boxd-sh/virtax/blob/v0.1.21/worker/vmm/src/vm/arch/x86_64/state.rs#L123-L177) | [Restored](../patches/0002-mark-and-rewind.patch#L430) |
| MSRs | the same | [Restored](../patches/0002-mark-and-rewind.patch#L411), with [some that KVM does not list](../patches/0002-mark-and-rewind.patch#L269). Refused if DE_CFG, VM_CR or a last-branch record changed, which KVM does not take back, or not always |
| TSC | the same | [Restored by its offset](../patches/0002-mark-and-rewind.patch#L507), not by a write of the MSR |
| Whether the processor is there: a guest can give it up | [`vcpu.rs:49`](https://github.com/boxd-sh/virtax/blob/v0.1.21/worker/vmm/src/vm/vcpu.rs#L49-L58) | [Refused](../patches/0007-rewind-guards.patch#L52-L58) if it is not. It is in the devices hash |
| KVM clock, both PICs, I/O APIC | [`arch/x86_64/state.rs:307`](https://github.com/boxd-sh/virtax/blob/v0.1.21/worker/vmm/src/vm/arch/x86_64/state.rs#L307-L326) | [Restored](../patches/0002-mark-and-rewind.patch#L462). The clock is set within a [20 us window](../patches/0002-mark-and-rewind.patch#L302) of the host's |
| Virtio transport: features, status, queues, positions | [`virtio/mod.rs:278`](https://github.com/boxd-sh/virtax/blob/v0.1.21/worker/vmm/src/vm/virtio/mod.rs#L278-L314) | [Restored](../patches/0002-mark-and-rewind.patch#L1708) |
| MSI-X table, enable, mask, pending | [`interrupts.rs:164`](https://github.com/boxd-sh/virtax/blob/v0.1.21/worker/vmm/src/vm/interrupts.rs#L164-L169) | Restored with the transport |
| Balloon | [`virtio/balloon.rs`](https://github.com/boxd-sh/virtax/blob/v0.1.21/worker/vmm/src/vm/virtio/balloon.rs#L22-L29) | Queues restored. Its counter is a statistic of the host's and goes on |
| Vsock | [`virtio/vsock/connections.rs:155`](https://github.com/boxd-sh/virtax/blob/v0.1.21/worker/vmm/src/vm/virtio/vsock/connections.rs#L155-L161) | The mark is refused with a stream open. A stream opened since [ends on the host's side](../patches/0002-mark-and-rewind.patch#L1922) |
| Serial port, RTC index, PCI address | [`serial.rs:41`](https://github.com/boxd-sh/virtax/blob/v0.1.21/worker/vmm/src/vm/serial.rs#L41-L64) | [Restored](../patches/0002-mark-and-rewind.patch#L1644) |
| Virtio-mem | [`virtio/mem.rs:88`](https://github.com/boxd-sh/virtax/blob/v0.1.21/worker/vmm/src/vm/virtio/mem.rs#L88-L94) | Refused if the memory was resized since |
| Hotplug events not read yet | [`hotplug.rs:23`](https://github.com/boxd-sh/virtax/blob/v0.1.21/worker/vmm/src/vm/hotplug.rs#L23-L29) | Refused if changed since |
| Disks | [`virtio/vhost_user.rs:657`](https://github.com/boxd-sh/virtax/blob/v0.1.21/worker/vmm/src/vm/virtio/vhost_user.rs#L647-L657): how far each queue got, as the storage server says when it is stopped. What is on a disk is the storage server's too | Refused if the machine used it since, a read too: [the position of a queue moved](../patches/0002-mark-and-rewind.patch#L1138), or the storage server took a request, which it numbers with 64 bits in [a region the VMM holds and a mark begins anew](../patches/0006-disk-use-count.patch#L281-L298). For a disk that the VMM serves from a file itself, [a flag](../patches/0006-disk-use-count.patch#L176) says so. What is on a disk is never put back |
| Net | [`virtio/net.rs:55`](https://github.com/boxd-sh/virtax/blob/v0.1.21/worker/vmm/src/vm/virtio/net.rs#L55-L63) | Refused: what was sent cannot be taken back |

## The proof

**The oracle.** [`Vm::oracle`](../patches/0002-mark-and-rewind.patch#L1255) takes a SHA-256 each of the memory (every page, read through the VMM's own mapping), the processor, the TSC, the interrupt chips with the KVM clock, and the devices. A rewind is exact when all five are the mark's. A hash of its own for each class says which class is wrong.

**What it leaves out**, because it is the host's and not the machine's: the MSRs that count on while the machine is held ([the TSC, hashed by itself, and Hyper-V's two clocks](../patches/0002-mark-and-rewind.patch#L309)), and the flags and host times that KVM hands out beside its clock. The KVM clock counts as equal when the mark's value lies within what the reads around it leave open, at most twice the 20 us window.

**What no hash sees:** the TLB (above), and what is under way inside KVM (see [limits](#limits)).

**The negative controls.** An oracle that always says "equal" proves nothing. So a build for tests can leave one part out of every rewind, and the check fails unless it catches that, in the right class ([`rewind/controls`](../rewind/controls)). There are 14:

| Left out | What has to catch it |
|---|---|
| All memory; one written page; a kept page not copied; a kept page copied from a later run | the memory hash |
| The processor | the processor hash |
| The TSC | the TSC hash |
| The KVM clock; the interrupt chips | the chips hash |
| All devices; MSI-X; vsock; balloon; serial port, RTC index and PCI address | the devices hash |
| The TLB flush | KVM's own count of flushes, as no hash can. The machine is kept on one processor of the host for it, as KVM on Intel also flushes, and counts it, when a machine moves to another |

**What it is run on** ([`rewind/check`](../rewind/check)): a loop of 1,000 rewinds; a guest with processes, timers and memory at work; 100 machines each marked at a random moment; every device changed and put back; 25 of the refusals below; a rewind that fails half way; and [what kept pages mean for all else](../rewind/src/kept.rs) after copy-back. The last of these finds a rewind that gives every page back exact and a second mark refused. It freezes the memory as a fork does, makes a second region over the layers, and finds the same bytes in it; no forked machine is started. A machine woken from its state by another VMM is then marked and copied back, exactly. Added since the nested results below: `flush`, where with copy-back and the machine kept on one processor KVM has to count a flush for each rewind, three more refusals, which make 25, and the disk used 65,536 times. On bare metal they were run on 2026-12-29.

The results, the same on both AMD hosts, bare metal and nested ([§1](../MEASUREMENTS.md#1-is-a-rewind-exact), which marked 20 machines at a random moment, not 100):

| | Release | Copy-back |
|---|---|---|
| The loop | 1,000 of 1,000 exact <!-- number: MEASUREMENTS.md §1 metal and nested, loop, release --> | 1,000 of 1,000 exact <!-- number: MEASUREMENTS.md §1 metal and nested, loop, copy-back --> |
| The guest at work | 1,000 of 1,000 exact <!-- number: MEASUREMENTS.md §1 metal and nested, working, release --> | 1,000 of 1,000 exact <!-- number: MEASUREMENTS.md §1 metal and nested, working, copy-back --> |
| Marks at a random moment | 40 of 40 exact <!-- number: MEASUREMENTS.md §1 metal and nested, marks at a random moment, release --> | 240 of 240 exact <!-- number: MEASUREMENTS.md §1 metal and nested, marks at a random moment, copy-back --> |
| Devices | 20 of 20 exact <!-- number: MEASUREMENTS.md §1 metal and nested, devices, release --> | 20 of 20 exact <!-- number: MEASUREMENTS.md §1 metal and nested, devices, copy-back --> |
| 25 refusals on bare metal, 22 nested; a rewind that fails half way; the 14 controls | passed <!-- number: MEASUREMENTS.md §1 metal and nested, refusals, torn, controls, release --> | passed <!-- number: MEASUREMENTS.md §1 metal and nested, refusals, torn, controls, copy-back --> |
| What kept pages mean for all else | | passed <!-- number: MEASUREMENTS.md §1 metal and nested, after copy-back --> |
| A flush for each rewind, by KVM's count (bare metal only) | | passed <!-- number: MEASUREMENTS.md §1 metal, flush --> |

**In the fuzz loop** the oracle looks at one rewind in 1,000 unless told otherwise, and a mismatch ends the campaign and keeps the inputs. So does a rewind that is refused, or that gives no answer in 30 s. Our campaigns, with copy-back, ran 1,159,452 executions on the nested host and 3,587,038 on bare metal, on 2026-12-29, there with 64 machines of each target side by side for ten minutes. The oracle looked at 1,111 and 3,523 of the rewinds, and all were exact ([§9](../MEASUREMENTS.md#9-campaigns)). <!-- number: MEASUREMENTS.md §9 nested and metal, all: Executions, and Rewinds looked at that were exact --> It did not look at the others.

**The refusals.** A refused rewind changes nothing, and in a build for tests the oracle is asked whether that is so, but for a machine that has no mark or has ended itself. 27 refusals were brought about on a machine: 25 by `rewind/check`, and the two for memory put away by `rewind/run put-away`, which needs the host to itself, was run on the nested host only and is not in the table above. The three for a processor given up and a machine that has ended itself were run on AMD only, nested and on bare metal. 3 more were seen in a unit test only, and 11 never.

<details>
<summary>All of the VMM's</summary>

- **On a machine, at the mark (14):** two processors; a net; started by firmware; memory that is not the host module's; asynchronous page faults on; a processor timer that counts by itself; a TSC of another rate; a device that needs a reset; a kernel ready to run machines of its own (EFER.SVME); a machine that gave its processor up; an open stream; a mark after a rewind; memory put away; a freeze that failed, by one mark too many.
- **On a machine, at the rewind (13):** no mark; EFER.SVME set since; DE_CFG changed; a last-branch record changed; coverage asked for outside the memory; memory resized; a net plugged in; a disk used; memory frozen by a snapshot or a fork; a hotplug event not read yet; memory put away; a machine that gave its processor up; one that has ended itself.
- **In a unit test only (3):** a shadow stack; CR4.VMXE, which takes an Intel processor; vsock packets still owed to the machine.
- **Never run (11):** [special registers that KVM does not take back as they read](../patches/0005-intel-segments.patch#L52), at the mark; a machine that has ended itself, at the mark; a storage server lost, at the mark; the same at the rewind; a disk whose size changed; a device that has requests to answer for 100 ms; VM_CR changed; [the number of MSRs that can be read](../patches/0002-mark-and-rewind.patch#L334) changed; a host too busy, at the mark, to read its clocks within the window; memory that is not one region of the module's; [a host module of ABI 1](../patches/0002-mark-and-rewind.patch#L1046).

A host that is too busy when the clocks are set back is no refusal: the rewind has begun, and it fails half way. So it does when KVM [does not take an MSR back](../patches/0002-mark-and-rewind.patch#L313-L322) that is not one of those looked at first.

The worker adds refusals of its own ([0040](../patches/0040-worker-mark-and-rewind.patch#L557)): the machine is not on this worker or is on its way to another; the worker cannot follow the cluster; the machine does not run, or is not to run on. At the mark also: its init has not begun its command yet; its memory layers are not known; it has 48 of them. See [limits](#limits).

</details>

A rewind that fails after it began to change the machine leaves one that can only be stopped: resume and save are refused ([`torn`](../patches/0002-mark-and-rewind.patch#L881)). That was run too.

## Reading the numbers

Every measured number comes from [MEASUREMENTS.md](../MEASUREMENTS.md), which says of each table on what host, when and with what command it was made. Limits such as "1,500 pages" are constants in the code, and are linked to it.

**Nested** means that the host is itself a virtual machine. Every exit of a guest costs more there, and we were advised not to benchmark on such hosts. **Bare metal is the one to quote:** one type of machine, Amazon EC2 c6a.metal (AMD EPYC 7R13, 192 processors, Linux 7.0), rented twice: on 2026-12-28 and into 2026-12-29, and again on 2026-12-29 (UTC). The second session has patches 0005 to 0007 and a corrected baseline; its numbers are quoted here unless the date says otherwise. The nested host is an AMD EPYC with 16 processors, on 2026-12-27 and 2026-12-28. A nested Intel host, on 2026-12-29, was for exactness only ([§12](../MEASUREMENTS.md#12-on-an-intel-host-nested)). A figure with two more in brackets is the median of the runs, with the lowest and the highest. <!-- number: MEASUREMENTS.md, hosts -->

- **About a millisecond in the median for 1,000 consecutive pages, the same each time, with copy-back** (bare metal): 914 us (899 to 963). The 99th percentile is 1,143 us, and 1,378 us in the highest run. With release the same pages take 3,271 us. The time grows with the pages written: 10,000 take 26,270 us with copy-back and 24,683 us with release, both slower than on the nested host. With copy-back, nothing between 1,000 and 10,000 was measured. <!-- number: MEASUREMENTS.md §2 metal, The call at 1,000 and 10,000 pages, and p99 at 1,000, copy-back -->
- **On a real target it is more than a millisecond.** On Valkey the steps of a rewind add up to 1,370 us with copy-back and 2,462 us with release (sums of a run's medians, bare metal, 2026-12-28; nested 2,146 and 3,493 us). <!-- number: MEASUREMENTS.md §3 phases, bare and nested, valkey, the rewind, sum of the medians -->
- **A mark is slower than most rewinds:** 17.5 ms (13.8 to 25.8) on bare metal, over 30 machines, and 6.7 ms on the nested host. Most of it is the host module freezing the memory, 13.7 of 17.0 ms at 100 pages; why that takes longer on bare metal we do not know. <!-- number: MEASUREMENTS.md §2 metal and nested, A mark, and metal, where the time of a mark goes -->
- **The tail.** On bare metal the 99th percentile of the call is 1.1 to 1.3 times its median. <!-- number: MEASUREMENTS.md §11, the tail is long --> In the worst run it was 34,903 us, where the median of the runs was 26,270 us: 10,000 pages, copy-back. <!-- number: MEASUREMENTS.md §2 metal, 10,000 pages, copy-back, p99 of the call (highest run), and The call --> On the nested host it is about twice the median.
- **Copy-back gains nothing at 10,000 pages.** It keeps 1,500 pages at most and releases the rest.
- **The like-for-like ratio to stock Virtax is 1.9 times** for one machine and 7.2 for four, over runs of 30 s: there our loop too goes through the public Rust SDK, the control node and the worker, with the same way of an input into the machine and back. It did 51.8 inputs a second with one machine and 192.8 with four, stock 26.8 at its best setting. Those runs of ours came after stock's block, not in turn with it. The worker's rewinds are in release mode. <!-- number: MEASUREMENTS.md §3 metal fair, 30 s, stock and through the worker -->
- **On a standalone VMM the loop is faster than that:** 89.6 inputs a second with release and 168.0 with copy-back, 3.3 and 6.3 times stock; with four machines 12.4 and 24.2 times. Part of that is that it has no worker and gives the input through shared memory, and not the rewind. <!-- number: MEASUREMENTS.md §3 metal fair, 30 s, release and copy-back -->
- **Our first baseline had a fault, and these ratios replace higher ones.** It limited the machines that start, wait or run an input, but not those being stopped, which piled up. So stock came out too slow, 22.0 inputs a second, and our ratios to it too high: 4.0, 7.8, 15 and 30 (2026-12-28). Stock was started anew before each run then too. [The fix](../fuzz/exec/src/stock.rs#L323) is in: a machine now counts until it is removed. New as well is that stock's runs went through our check for a quiet host. The ratios on the nested host are from before the fix. <!-- number: MEASUREMENTS.md §3, the ratios of the first session -->
- **The ratios are with coverage steering off.** With one rewound machine, both sides then take inputs from the same list in the same order, each as far as it gets in 30 s. A real campaign steers by coverage and keeps the inputs that write much. Copy-back then made 68.9 inputs a second on one Valkey machine and release 52.0, only 1.3 times as many (bare metal, 2026-12-28; nested 30.1 and 19.4, 1.6 times). <!-- number: MEASUREMENTS.md §3 feedback, bare and nested, valkey, 1 machine --> The stock loop takes no feedback, so there is no ratio to it.
- **Most of an input is the machine's own run:** 72% of the mean input on Valkey with release, 63% with copy-back (bare metal, 2026-12-28; nested 91% and 86%). <!-- number: MEASUREMENTS.md §3 phases, bare and nested, valkey, the machine's own run, of the mean input --> That has the page faults on released pages in it, which copy-back avoids for the pages it keeps. The rest of it no rewind can make faster.
- **The bare-metal ratios are to a stock Virtax that was started anew before every run,** as it slows down from run to run on one worker ([#3072](https://github.com/boxd-sh/virtax/issues/3072)), and a new start undoes it. It slows down within a run too, also with the fixed baseline, so the ratio grows with the length: through the worker, one machine has 1.9 times over 30 s, 2.6 over 120 s and 3.3 over 300 s. The first two are of three runs a side; the last is of one, and stock's had 3 failed inputs. Stock's setting, eight at a time, was the best at 30 s; no other was tried at 120 or 300 s. Every run counted was clean by our check. One of stock at 120 s, the fastest of four, was not, and is left out; with it no ratio of medians at that length would change by more than 0.1. <!-- number: MEASUREMENTS.md §3 metal fair, and the text under it -->
- **The figures for 64 machines** ([§3](../MEASUREMENTS.md#3-the-fuzz-loop-against-stock-virtax)) say what each side reached at the settings we tried, not how much faster one rewind is. Stock was slower with 32 inputs at a time than with 8. <!-- number: MEASUREMENTS.md §3 metal fair, stock at each setting -->
- **The baseline** starts a new machine from a point for each input through the public Rust SDK. It gets machines started ahead of time, and disk copies and removals beside the inputs. On bare metal it was tried with four, eight, 16 and 32 inputs at a time, and the best median counts, which is with eight; on the nested host [with two or eight](../fuzz/bin/bench#L8-L9), and the better of the two in each round. One rewound machine runs one. The standalone loop has no worker and gives its inputs through shared memory, so there the two sides differ in more than the rewind. Ours also gets further down that list, so the mix of inputs is not the same. Of four rewound machines, three have other mutations; of 64, 63.
- [What came out worse than hoped](../MEASUREMENTS.md#11-what-is-worse-than-hoped-and-what-is-not-here) has a section of its own.

## What it unlocks

**A fuzz loop** ([`fuzz/`](../fuzz/)). One machine is marked when its target is ready. Each input is written into its memory, runs, and is undone by a rewind, together with all it did to the target and to the guest's kernel. The guest speaks to the host through [one I/O port](../patches/0001-harness-port-and-wait.patch#L81), with no network device. There are two targets: Valkey 9.2.2 with 100,000 keys loaded, and Virtax's own host module, loaded inside a guest. [The fuzzer's core](../fuzz/core/) is written by hand and has no dependencies.

**`vx machine mark` and `vx machine rewind`** ([0040](../patches/0040-worker-mark-and-rewind.patch), [0041](../patches/0041-control-mark-and-rewind.patch), [0042](../patches/0042-sdk-and-vx-mark-and-rewind.patch)). The same two orders for a machine of a real worker, through the control API, the worker, the Rust SDK and the CLI. The machine is created with the label `rewind=true`, which starts its kernel with `no-kvmapf`. A shell on `vx machine console` stays open through a rewind. Nothing under Virtax's `cluster/` is changed, so its rules version is as it was.

**Points as corpus** ([`fuzz/points/`](../fuzz/points/)). A crash found on a cluster is kept as a Virtax point: the instant before the input, with the input in it. `fuzz open` starts a machine from it, delivers the input and holds the target at the crash; stock v0.1.21 can open one too. Several machines from one point share a corpus. **A negative result:** we also let a rule pick deep states and started campaigns there. In each of 4 rounds such a campaign reached edges that the one from the base point did not, but fewer than another campaign from the base with other random numbers did (nested, [§10](../MEASUREMENTS.md#10-earlier-runs-of-the-fuzzer)). So we claim nothing for it. <!-- number: MEASUREMENTS.md §10 earlier states, 0 of 4 rounds -->

**Backtracking** ([`harness/amb/`](../harness/amb/)). A guest program calls `guess(n)` and `fail()`, and becomes a search. The machine is marked at the first guess. Each `fail` puts the whole machine back there, files and processes too, and **the way to the latest guess is run again with the same answers, not restored**. So it is right only for a program that asks the same questions when it is given the same answers. The host ends the search when a repeated guess asks for another `n`, or when the program fails or ends on the way; any other difference goes unseen. One case of its check [failed once on bare metal](#limits), by chance. A way has [at most 64 guesses](../harness/amb/src/search.rs#L20).

A mark for each guess would avoid the repetition, and is future work. The module cannot do it with its layers: RELEASE takes pages from the top layer only ([`release.zig:12`](https://github.com/boxd-sh/virtax/blob/v0.1.21/worker/kernel/zig/release.zig#L12)), and no call takes a frozen layer out of a live chain so that the machine sees what lies below it. A merge puts one layer in the place of several, [with the highest copy of each page](https://github.com/boxd-sh/virtax/blob/v0.1.21/worker/kernel/zig/merge.zig#L23-L28), so the machine sees the same bytes; a forget [refuses a layer that a chain has](https://github.com/boxd-sh/virtax/blob/v0.1.21/worker/kernel/zig/control.zig#L223-L225).

**The dirty-page view** ([`view/`](../view/)). A rewind knows which pages were written. The view draws them over the machine's memory and says whose they were at the mark: the target's, by region, the kernel's, or unknown, which is always shown. [Three pictures](../view/pictures/) are in the repository. It works in release mode only.

## What was found

We planted one bug in a copy of each target, to see whether the fuzzer finds a bug at all: [one in Valkey](../targets/valkey/planted.patch), [one in the host module](../targets/module/planted.patch). It found both from the seeds: the one in the module in 8 of 8 campaigns, and the one in Valkey in 1 of 26, so that one cannot be counted on (nested, on 2026-12-27, before the final build, [§10](../MEASUREMENTS.md#10-earlier-runs-of-the-fuzzer)). <!-- number: MEASUREMENTS.md §10 earlier planted, Campaigns that found it -->

These are bugs that we put there. They say nothing about Valkey or Virtax.

The oracle also found a fault of ours, on a machine marked at a random moment. The mark had caught the balloon device after it answered a request and before it asked to be told of the next; the oracle's own second look then let it do so, and one word of memory differed after each rewind. Memory is now [hashed before the devices go on](../patches/0002-mark-and-rewind.patch#L1250-L1271).

**Four bugs in Virtax.** We reported the first by e-mail on 2026-12-28, and all four in a message on 2026-12-29. The maintainers confirmed them by reading `main`, and opened an issue for each that day. The issues do not say that one was reproduced there. Each names a change that mends it, for the release after 0.1.27.

- **[#3071](https://github.com/boxd-sh/virtax/issues/3071): when the host module puts memory away and is told to keep under two pages in RAM, a touch of a machine's memory waits for ever.** The module target's own harness met it on 2026-12-27, while it was being written; no fuzz campaign was the first to find it. Run on 2026-12-28 on the unpatched module of 0.1.21 and of 0.1.24: with limits of 0 and of one page it stood still, with two pages it ended well. The harness has kept its limit [at 24 pages or more](../harness/src/bin/module/world.rs#L626) since. With that rule taken out, the fuzzer on rewind found the bug again by itself in about eight minutes (nested, 2026-12-28, one run). The logs of these runs are not in this repository.
- **[#3072](https://github.com/boxd-sh/virtax/issues/3072): a worker makes, stops and removes machines more slowly the longer it runs.** We saw it as a stock Virtax that slows down from run to run, until the worker is started anew ([the series in §3](../MEASUREMENTS.md#3-the-fuzz-loop-against-stock-virtax)). The cause, that the worker never forgets an order its storage server has answered, we inferred from the worker's journal; the maintainers confirmed it by reading. They say in the issue that [#3065](https://github.com/boxd-sh/virtax/pull/3065), merged into `main` on 2026-12-30, fixes it, for v0.1.28. We have not run that fix: everything here is on v0.1.21.
- **[#3073](https://github.com/boxd-sh/virtax/issues/3073): two machines started at the same instant can get one name for their VMM's socket, and one start then ends the other's VMM.** Seven of stock's inputs failed in the session of 2026-12-29, each with "no such machine" ([the logs](../measurements/logs/2026-12-29-bare-metal/)). In the worker's journal, which is not in this repository, another start is refused each time because "this vmm already has a machine". The cause is by reading, ours and theirs.
- **[#3074](https://github.com/boxd-sh/virtax/issues/3074): a device whose driver takes DRIVER_OK back without a reset is still served, and skipped when the machine's state is saved.** We read it while we closed the same gap for disks in a rewind ([0006](../patches/0006-disk-use-count.patch)). Not reproduced. A mark has it too ([limits](#limits)).

**Two more had been reported by others.** [0007](../patches/0007-rewind-guards.patch) guards a mark and a rewind against two faults of v0.1.21, the version we work on, that we met in our own tests on 2026-12-29. Later releases have mended both, so we did not report them: a machine held still did not finish every access its processors had begun ([#2526](https://github.com/boxd-sh/virtax/issues/2526), fixed in v0.1.26), and a pause waited for ever for a processor whose thread had ended ([#2249](https://github.com/boxd-sh/virtax/issues/2249), fixed in v0.1.22).

## Reading path

Five places, in this order, carry the mechanism.

1. [`patches/0002`, `vm/rewind.rs`](../patches/0002-mark-and-rewind.patch#L1457): the mark, the refusals and the order in which a machine is put back.
2. [`patches/0002`, `vm/arch/x86_64/live.rs`](../patches/0002-mark-and-rewind.patch#L245): the processor and the clocks on a vCPU that has already run, and what KVM does not take back.
3. [`patches/0003`](../patches/0003-rewind-test-controls.patch) and [`rewind/controls`](../rewind/controls): what each negative control leaves out, and what has to notice.
4. [`patches/0004`](../patches/0004-rewind-copy-back.patch#L172): copy-back, and the flush it depends on.
5. [`patches/0040`, `work/rewind.rs`](../patches/0040-worker-mark-and-rewind.patch#L582): the same under a real worker, which has to know of the new memory layer.

## What is ours, and what is not

**Everything in this repository was made during the hackathon.** The first commit is of 2026-12-26, and the history shows the rest.

Not ours, and used as it is:

- Virtax v0.1.21: the VMM, the host module, the worker, the control plane, the SDK. Our changes to it are the thirteen patches in `patches/`, and `targets/module/planted.patch`, which plants a bug in a copy of the host module. One file of ours, `rewind/src/standalone.rs`, follows one of its tests.
- Valkey 9.2.2 and Linux 6.18.66, fetched and built as targets.
- Rust crates, all of them ones that Virtax's own `Cargo.lock` pins, in the same versions.

**New in Virtax:** Mark and Rewind on a live machine, in the VMM and through the public API; and a batched release in the host module ([0021](../patches/0021-module-batched-release.patch)), which is an option. For 1,000 pages that follow each other it took the release from 2,618 to 899 us (bare metal, 2026-12-28, [§8](../MEASUREMENTS.md#8-the-modules-batched-release); nested, from 2,803 to 1,189). <!-- number: MEASUREMENTS.md §8 bare and nested, 1,000 pages, stock and batched, Release, and copy --> Pages that each lie alone get slower by it, by 3 to 15% in an earlier run whose log was not kept (nested, §8). <!-- number: MEASUREMENTS.md §8, the text above the tables --> Everything else here works with the release's own module, and is measured with it.

## Limits

**What a machine has to be**

- One vCPU, with no room to grow; x86-64; started by a kernel and not by firmware; memory in Virtax's host module; no network device; `no-kvmapf` on the kernel's command line.
- Everything is pinned to Virtax v0.1.21.
- **Measured on AMD; on Intel, exact on one nested host and, in the loop test alone, on a second.** The numbers are from two AMD EPYC hosts, one of them bare metal. On a Xeon 6975P-C with Linux 7.0, on 2026-12-29, the loop, a guest at work, machines marked at a random moment and the devices were all exact, in both modes ([§12](../MEASUREMENTS.md#12-on-an-intel-host-nested)). <!-- number: MEASUREMENTS.md §12, with it --> That takes [0005](../patches/0005-intel-segments.patch): KVM on Intel, when it runs unrestricted guests, [sets the "accessed" bit](https://github.com/torvalds/linux/blob/v7.0/arch/x86/kvm/vmx/vmx.c#L3816-L3828) of every segment but the LDT's each time they are set, and an unusable one can read without it. Without the patch no rewind there was exact. The second host was a hosted runner of CI with the same model of processor, on the same day: the loop was exact in both modes, 1,000 of 1,000 each. <!-- number: MEASUREMENTS.md §12, on a second Intel host -->
- **What is open on Intel.** On the first host 13 of the 14 controls were caught as they stood. The one for the TLB was caught only in runs with the machine kept on one processor; [`rewind/controls`](../rewind/controls) does that now, and on the CI runner all 14 were caught with that version. The `flush` suite was run on AMD only. Three refusals could not be brought about: a guest ready to run machines of its own (EFER.SVME), a changed DE_CFG and recorded last branches. So `rewind/check` says that `refusals` failed there. <!-- number: MEASUREMENTS.md §12, the text under the table --> `vx machine rewind` and the campaigns were not run on Intel, nor was anything on bare-metal Intel, and we claim no speed there. The last-branch stack and the SGX key hash are neither restored nor noticed there.
- **[0006](../patches/0006-disk-use-count.patch) and [0007](../patches/0007-rewind-guards.patch) were run on Intel by CI only:** they were in the VMM there for the loop and the controls. What they refuse was not tried on Intel. On AMD they are measured: with 0005 to 0007 in, the suites of `rewind/check` passed in both modes on bare metal on 2026-12-29, as tabled ([§1](../MEASUREMENTS.md#1-is-a-rewind-exact)), and the bare-metal numbers of that date have them in. Before that, on the same day, they passed in two shorter rehearsals on a nested AMD host with 8 processors, with loops of 100 rewinds, which are in no table. With 0006 a mark has one more message for each disk of a storage server, and a rewind reads that disk's region. What the three cost by themselves was not measured: no build without them ran beside one with them.
- Refused as well: more than one vCPU, a machine that uses a shadow stack or is ready to run machines of its own, a processor timer that counts by itself, a TSC of another rate than the host's, a device that needs a reset, an open vsock stream, and, since the mark, resized memory, a device plugged in, a disk used, or a snapshot or fork. So is a machine that gave its processor up or has ended itself. [The whole list](#the-proof) says which of these were run.
- **Not run on bare metal:** the campaigns that look for the planted bugs, and those from saved states; the suites for memory that was put away and for the patched host module; the host-module target's loop with coverage steering. Arm was not run at all, and a machine with two processors only to see it refused.
- **One check failed on bare metal, once:** the case `odd turncoat` of `harness/amb`, in release mode; it passed with copy-back in the same session. Its guest drew at random whether it fails, and the test wants the host to catch it failing where it guessed before. This time it drew no failure after its last rewind and ran to its end, so there was nothing to catch: the test's own chance, not a rewind, which was exact. Run 300 times more on a nested AMD host on 2026-12-29, in release mode, 296 passed and 4 ended the same way, with every rewind exact in all 300 ([§13](../MEASUREMENTS.md#13-the-second-session-on-bare-metal-the-host-and-the-checks)). <!-- number: MEASUREMENTS.md §13, the text under the checks --> The guest has since been changed to fail when it drew nothing, so that it is run again: 300 of 300 passed after that, nested.
- AVIC was never run. It was off on our bare-metal host; Linux 6.18 [turns it on by default](https://github.com/torvalds/linux/blob/v6.18/arch/x86/kvm/svm/avic.c#L1182-L1184) on Zen 4 and later with x2AVIC.
- Arm is not supported: the VMM answers a mark there with ["not on this processor"](../patches/0002-mark-and-rewind.patch#L219).

**What does not come back**

- Packets sent, characters printed on the console, and the host's time. The machine's own clocks do go back, but its CMOS clock answers with [the host's time](https://github.com/boxd-sh/virtax/blob/v0.1.21/worker/vmm/src/vm/arch/x86_64/legacy.rs#L145), so a program that reads that one can tell.
- Disks. Any request to a disk after the mark, a read too, refuses the rewind. Work has to be on tmpfs, and programs have to be loaded before the mark. The position of a queue has 16 bits and a disk that is reset begins again at 0, so positions alone do not tell. The storage server's numbers do, and the VMM's flag for a disk it serves from a file ([0006](../patches/0006-disk-use-count.patch)). A disk that was reset since the mark counts as used, and so does one whose storage server gives no region for its numbers. So does one that was started and whose driver took DRIVER_OK back without a reset. On AMD, nested and on bare metal, on 2026-12-29, a rewind was refused after 65,536 and 131,072 requests and after a reset, and one with the disk not used went ahead. That was with a disk served from a file. Through the installed storage server, by the public command ([`ci/measure/disk-use`](../ci/measure/disk-use)), a rewind was refused after 1, 65,535, 65,536, 65,537 and 131,072 requests, and went ahead after none.
- The guest's random generator goes back with its memory, so random numbers drawn after a rewind can repeat. Do not make keys in a machine that is rewound.
- It is not deterministic replay. The machine is at the same instant again; what happens next can differ.

**What is not noticed**

- KVM can hold a vCPU in a halt of its own while the host brings back a page ([`x86.c:13861`](https://github.com/torvalds/linux/blob/v6.18/arch/x86/kvm/x86.c#L13861-L13870)). No KVM call shows that, so neither the rewind nor the oracle sees one under way. By our reading it takes a page that the host has to bring back. Not shown either way.
- An interrupt message for which KVM finds no single processor at once, such as a broadcast, goes through a kernel worker and [is not waited for](https://github.com/torvalds/linux/blob/v6.18/virt/kvm/eventfd.c#L220-L224).
- A performance-counter interrupt that KVM [has not delivered](https://github.com/torvalds/linux/blob/v6.18/arch/x86/kvm/x86.c#L11122) when the machine is paused is neither put back nor noticed.
- A 32-bit guest with PAE paging that changed its page-directory pointers in memory and did not load CR3 again: a processor that keeps them, as Intel's does, still uses the old ones. A mark has KVM set the special registers it read ([0005](../patches/0005-intel-segments.patch)), and KVM then [loads the pointers from memory](https://github.com/torvalds/linux/blob/v6.18/arch/x86/kvm/x86.c#L12324-L12325), so a mark changes what such a guest runs on.
- A device other than a disk whose driver took DRIVER_OK back without a reset is not held during a mark or a rewind, and that is not noticed. Virtax skips such a device too when it saves a machine's state ([#3074](https://github.com/boxd-sh/virtax/issues/3074)).
- Shadow paging (`ept=0`, `npt=0`) is not checked for.

**Marks**

- A machine has one mark. Once it was put back, it keeps that mark, and a new one is refused.
- Each mark adds a memory layer, and [the module takes 64](https://github.com/boxd-sh/virtax/blob/v0.1.21/worker/kernel/zig/abi.zig#L3). Rewinds add none.
- A mark takes longer than a rewind of few pages: 17.5 ms (13.8 to 25.8) over 30 machines on bare metal ([§2](../MEASUREMENTS.md#2-how-long-does-a-rewind-take)). <!-- number: MEASUREMENTS.md §2 metal, A mark -->
- A mark ends the connection that the VMM keeps to the guest's init between calls. The next call opens it again.
- When the host module has put pages away that were written since the mark, the rewind is refused until they are back.

**Copy-back**

- It helps with inputs that write few pages beyond the kept ones. The first 1,500 pages to qualify stay kept until the machine ends. Neither constant was tuned.
- Up to 1,500 more pages stay in the machine's top layer, for a capture to save or for the module to put away.
- If the module cannot read back a frozen page that it put away, just as the VMM copies it, the VMM ends, where it should report a failed rewind. The machine is lost either way. This is read, not run.
- The pages a rewind reports are then the kept ones whose bytes changed, and all others that were written. A rewind that releases, after ones that copied back, [lists the kept pages too](../patches/0004-rewind-copy-back.patch#L47-L50), written since or not.

**`vx machine mark` and `rewind`**

1. They need the patched worker, control node, VMM and `vx`, and an `oci` machine made with the label `rewind=true`. On an `efi` machine the label does nothing, and nothing says so until the mark is refused.
2. A disk used after the mark refuses the rewind.
3. A running `vx machine exec` refuses the mark, and one begun after the mark is cut off by the rewind. A console survives, but what was typed on it after the mark and not read yet is lost.
4. Once put back, a machine keeps that mark until it has a new VMM (stop and start, or hibernate and wake) or restarts from inside.
5. A stop, a hibernation, a move, a restart from inside, a capture or a fork ends the mark. `vx machine get` does not show whether there is one.
6. The worker stops marking at [48 layers](../patches/0040-worker-mark-and-rewind.patch#L514), so that a capture still has room. A machine started from a point with that many cannot be marked.
7. What the guest's init was told since the mark, it is told again after the rewind, and each telling writes the machine's `files` again. If those lie on a disk that is a use of it, and the next rewind is refused. On a read-only root the telling fails, and nothing says so.
8. If the machine's command ends after the mark, the machine stops, and a rewind is refused. For a short time a rewind can still say "back" before the machine stops.
9. Moves between workers were not run: each of our clusters had one host.
10. Only the Rust SDK and `vx` have the calls. The Python and TypeScript SDKs do not.
11. The worker [always asks for a release](../patches/0040-worker-mark-and-rewind.patch#L628-L631), so no copy-back number here applies to it.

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

[LICENSE](../LICENSE) names the files, [REUSE.toml](../REUSE.toml) says the same for tools, [NOTICE](../NOTICE) has the notices and what is fetched when something is built, and [LICENSES/](../LICENSES/) has the texts.

Required Notice: Copyright (c) 2026 Azin Tech Operating Company B.V.
