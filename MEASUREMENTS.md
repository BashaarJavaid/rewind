# Measurements

Every number that Rewind quotes comes from here. Each table names its host, the date (UTC) and the command, and is worked out by `ci/measure/report` from the logs of that command; no number in a table is typed.

**Read this first**

- **Three hosts.** *Nested* is a cloud machine whose own processors are virtual: every exit of a guest there costs several times what it costs on real hardware. The organizers advise against benchmarks on such a host. *Bare metal* is the one to quote: an Amazon EC2 c6a.metal, rented twice for these runs. Both have AMD processors. The third, a nested *Intel* host, is for exactness only ([section 12](#12-on-an-intel-host-nested)). One check in section 3 is from another nested host, and one in section 12 from hosted runners of CI, and they say so.
- **Two sessions on bare metal.** *The first* was on 2026-12-28 and into 2026-12-29 UTC, before patches 0005, 0006 and 0007 and with a baseline that had a fault ([section 3](#3-the-fuzz-loop-against-stock-virtax)). *The second*, on 2026-12-29 from 13:51 to 16:25 UTC, is the one to quote where it has a number: with all of `patches/` but the batched release of [section 8](#8-the-modules-batched-release), at commit bf0c25c, and with the fixed baseline. Same type of machine, same kernel (Linux 7.0.0-1021-aws), another rental; its disk was a gp3 volume of 200 GB, with 16,000 IOPS and 1,000 MiB/s. What it did not run, and the one check that failed in it, are in [section 13](#13-the-second-session-on-bare-metal-the-host-and-the-checks). The nested AMD tables are from before those three patches and that fix too.
- **A run** is one start of the tool. "Median (lowest to highest)" is over at least five runs, but for the second session's fuzz loops, which had three or, where the table says so, one; and a run's own number is the median of all rewinds in it, unless the table says otherwise.
- **A clean run:** the host took less than half a processor for anything else before it, nothing was built beside it, and the host of the host kept no more than 2% of the processors' time. Runs that were not clean are counted and left out.
- **The machine** is always one processor and 1 GiB, with no network device. "Ours" is Virtax v0.1.21 with `patches/`; "stock" is the release as installed, compared by sha256 before each run.
- **Two ways to rewind.** *Release* gives every written page back to the host module (the default). *Copy-back* copies the pages that are written again and again, 1,500 at most, back in place, and has KVM flush the TLB.

To make all of it again on a host: `REWIND_HOST=USER@ADDRESS ci/measure/all NAME BUNDLE LOGS`, with a patched checkout in `work/NAME`; one table: the command under it, in the checkout, under `ci/on-host.sh --exclusive`. Then `ci/measure/report MEASUREMENTS.md metal=LOGS`.

The logs behind every table here are in [`measurements/logs`](measurements/logs/), each folder with a README that says what was left out. This gives all the tables again, with no change:

```
L=measurements/logs
ci/measure/report MEASUREMENTS.md metal=$L/2026-12-29-bare-metal bare=$L/2026-12-28-bare-metal \
    whole=$L/2026-12-28-bare-metal-whole-host nested=$L/2026-12-28-nested earlier=$L/2026-12-27-nested \
    intel=$L/2026-12-29-nested-intel
```

Numbers that stand only in the text, from checks beside the tables, have their logs there in part.

## 1. Is a rewind exact?

"Exact" means that five SHA-256s (memory, processor, TSC, interrupt chips and clock, devices) are the same after the rewind as at the mark. The suites `refusals`, `torn` and `after copy-back` pass or fail as a whole; `controls` passes when each of its 14 broken rewinds is told: 13 by the oracle, in the class of state that was left out, and `tlb` by the flush counter that KVM keeps, as no hash sees a TLB. In the second session on bare metal `refusals` had 25 refusals, in all other AMD tables 22. New there are `flush` (with copy-back and the machine on one processor of the host, KVM has to count a flush for each rewind) and `a disk of the storage server`: through `vx machine rewind`, a rewind went ahead after no request to the disk and was refused after 1, 65,535, 65,536, 65,537 and 131,072. Earlier on that day the same suites passed in two shorter rehearsals on a nested AMD host with 8 processors, with loops of 100 rewinds, at commit bdcdcb9; they are in no table.

**Bare metal, 2026-12-29, the second session: with the fixed baseline and patches 0005 to 0007**

<!-- metal exact -->
| Suite | Release | Copy-back |
|---|---|---|
| loop | PASS, 1,000 of 1,000 exact | PASS, 1,000 of 1,000 exact |
| working | PASS, 1,000 of 1,000 exact | PASS, 1,000 of 1,000 exact |
| marks at a random moment | PASS, 40 of 40 exact | PASS, 240 of 240 exact |
| devices | PASS, 20 of 20 exact | PASS, 20 of 20 exact |
| refusals | PASS | PASS |
| torn | PASS | PASS |
| after copy-back |  | PASS |
| flush |  | PASS |
| controls | PASS, each told | PASS, each told |
| a disk of the storage server | PASS |  |

*bare, Amazon EC2 c6a.metal; AMD EPYC 7R13 48-Core Processor, 192 processors, 376GiB, kernel 7.0.0-1021-aws; starts from 2026-12-29T13:58:20Z to 2026-12-29T14:18:23Z; `RUNS=5 MACHINES=20 REWINDS=1000 ci/measure/exact release copy-back controls`; measured at commit bf0c25c24fda*
<!-- end -->

**Bare metal, 2026-12-28, before the baseline fix and before 0005**

<!-- bare exact -->
| Suite | Release | Copy-back |
|---|---|---|
| loop | PASS, 1,000 of 1,000 exact | PASS, 1,000 of 1,000 exact |
| working | PASS, 1,000 of 1,000 exact | PASS, 1,000 of 1,000 exact |
| marks at a random moment | PASS, 40 of 40 exact | PASS, 240 of 240 exact |
| devices | PASS, 20 of 20 exact | PASS, 20 of 20 exact |
| refusals | PASS | PASS |
| torn | PASS | PASS |
| after copy-back |  | PASS |
| controls | PASS, each told | PASS, each told |

*bare, Amazon EC2 c6a.metal; AMD EPYC 7R13 48-Core Processor, 192 processors, 376GiB, kernel 7.0.0-1021-aws; 2026-12-28T21:17:10Z; `RUNS=5 ci/measure/exact release copy-back controls`*
<!-- end -->

**Nested**

<!-- nested exact -->
| Suite | Release | Copy-back |
|---|---|---|
| loop | PASS, 1,000 of 1,000 exact | PASS, 1,000 of 1,000 exact |
| working | PASS, 1,000 of 1,000 exact | PASS, 1,000 of 1,000 exact |
| marks at a random moment | PASS, 40 of 40 exact | PASS, 240 of 240 exact |
| devices | PASS, 20 of 20 exact | PASS, 20 of 20 exact |
| refusals | PASS | PASS |
| torn | PASS | PASS |
| after copy-back |  | PASS |
| controls | PASS, each told | PASS, each told |
| control-cpu |  | PASS, each told |

*nested; AMD EPYC, 16 processors, 31GiB, kernel 6.18.0-boxd6; 2026-12-28T01:41:39Z; `ci/measure/exact release copy-back controls (RUNS=5)`*

*nested; AMD EPYC, 16 processors, 31GiB, kernel 6.18.0-boxd6; 2026-12-28T04:25:08Z; `RUNS=5 ci/measure/exact controls`*
<!-- end -->

## 2. How long does a rewind take?

A program in the guest writes so many pages that follow each other, says so at the harness port, and the machine is rewound. Microseconds; the steps are medians. The guest's own kernel writes some 80 pages more.

**Bare metal, 2026-12-29, the second session: with the fixed baseline and patches 0005 to 0007**

<!-- metal rewind -->
| Pages written | Mode | Runs x rewinds | Pages put back | Pause | Release, and copy | Devices | CPU | Resume | **All five** | The call, as its caller sees it | p99 of the call | Rewinds a second, one after another |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 100 | release | 5 x 2,000 | 166 | 19 | 462 | 266 | 22 | 139 | 920 (902 to 958) | 1,038 (1,022 to 1,080) | 1,314 (1,266 to 1,556) | 963 |
| 100 | copy-back | 5 x 2,000 | 130 | 18 | 68 | 266 | 26 | 138 | 529 (499 to 552) | 640 (611 to 663) | 785 (739 to 798) | 1,562 |
| 1,000 | release | 5 x 1,000 | 1,070 | 20 | 2,633 | 287 | 23 | 140 | 3,117 (3,016 to 3,246) | 3,271 (3,212 to 3,404) | 3,924 (3,722 to 4,077) | 306 |
| 1,000 | copy-back | 5 x 1,000 | 1,031 | 19 | 324 | 268 | 26 | 139 | 799 (783 to 847) | 914 (899 to 963) | 1,143 (1,083 to 1,378) | 1,094 |
| 10,000 | release | 5 x 100 | 10,086 | 32 | 23,607 | 504 | 29 | 164 | 24,320 (24,204 to 25,030) | 24,683 (24,662 to 25,470) | 26,211 (25,700 to 27,204) | 41 |
| 10,000 | copy-back | 5 x 100 | 10,042 | 25 | 24,911 | 564 | 33 | 159 | 25,716 (25,026 to 26,637) | 26,270 (25,358 to 27,056) | 33,873 (33,418 to 34,903) | 38 |

**The worst tail:** a 99th percentile of 34.9 ms for the call, in a run of 10,000 pages, copy-back.

**A mark**, with no hash and nothing marked before, took 17.5 (13.8 to 25.8) ms: 30 machines, one mark each, as its caller sees it.

*bare, Amazon EC2 c6a.metal; AMD EPYC 7R13 48-Core Processor, 192 processors, 376GiB, kernel 7.0.0-1021-aws; 2026-12-29T15:47:06Z; `RUNS=5 ci/measure/rewind`; measured at commit bf0c25c24fda*
<!-- end -->

**Bare metal, 2026-12-28, before the baseline fix and before 0005**

<!-- bare rewind -->
| Pages written | Mode | Runs x rewinds | Pages put back | Pause | Release, and copy | Devices | CPU | Resume | **All five** | The call, as its caller sees it | p99 of the call | Rewinds a second, one after another |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 100 | release | 5 x 2,000 | 167 | 19 | 469 | 264 | 22 | 140 | 913 (899 to 1,012) | 1,033 (1,016 to 1,138) | 1,425 (1,213 to 1,448) | 968 |
| 100 | copy-back | 5 x 2,000 | 130 | 18 | 70 | 273 | 26 | 139 | 543 (526 to 548) | 654 (642 to 667) | 801 (766 to 809) | 1,529 |
| 1,000 | release | 5 x 1,000 | 1,069 | 20 | 2,712 | 284 | 22 | 139 | 3,185 (3,101 to 3,353) | 3,406 (3,314 to 3,607) | 4,002 (3,940 to 4,316) | 294 |
| 1,000 | copy-back | 5 x 1,000 | 1,030 | 18 | 397 | 264 | 26 | 142 | 857 (789 to 868) | 981 (902 to 992) | 1,323 (1,080 to 1,403) | 1,019 |
| 10,000 | release | 5 x 100 | 10,101 | 25 | 23,860 | 542 | 31 | 164 | 24,689 (24,135 to 26,393) | 25,130 (24,546 to 26,755) | 27,788 (26,838 to 28,391) | 40 |
| 10,000 | copy-back | 5 x 100 | 10,053 | 24 | 23,318 | 559 | 39 | 180 | 24,087 (23,703 to 25,127) | 24,403 (24,125 to 25,551) | 34,282 (32,862 to 35,887) | 41 |

**The worst tail:** a 99th percentile of 35.9 ms for the call, in a run of 10,000 pages, copy-back.

**A mark**, with no hash and nothing marked before, took 17.5 (12.4 to 25.0) ms: 30 machines, one mark each, as its caller sees it.

*bare, Amazon EC2 c6a.metal; AMD EPYC 7R13 48-Core Processor, 192 processors, 376GiB, kernel 7.0.0-1021-aws; 2026-12-28T21:36:08Z; `RUNS=5 ci/measure/rewind`*
<!-- end -->

**Nested**

<!-- nested rewind -->
| Pages written | Mode | Runs x rewinds | Pages put back | Pause | Release, and copy | Devices | CPU | Resume | **All five** | The call, as its caller sees it | p99 of the call | Rewinds a second, one after another |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 100 | release | 5 x 2,000 | 176 | 37 | 548 | 465 | 25 | 113 | 1,184 (1,183 to 1,401) | 1,562 (1,545 to 1,794) | 3,010 (2,898 to 3,412) | 640 |
| 100 | copy-back | 5 x 2,000 | 132 | 34 | 87 | 380 | 27 | 103 | 647 (623 to 677) | 911 (880 to 945) | 1,616 (1,552 to 1,798) | 1,098 |
| 1,000 | release | 5 x 1,000 | 1,080 | 51 | 2,704 | 687 | 33 | 142 | 3,614 (3,544 to 4,201) | 4,086 (4,023 to 4,696) | 9,263 (9,021 to 9,377) | 245 |
| 1,000 | copy-back | 5 x 1,000 | 1,032 | 36 | 416 | 410 | 31 | 111 | 1,037 (929 to 1,207) | 1,325 (1,198 to 1,465) | 2,380 (2,150 to 2,713) | 755 |
| 10,000 | release | 5 x 100 | 10,116 | 57 | 21,786 | 792 | 38 | 146 | 22,853 (22,666 to 24,231) | 23,607 (23,208 to 24,789) | 54,917 (51,831 to 60,953) | 42 |
| 10,000 | copy-back | 5 x 100 | 10,062 | 62 | 21,413 | 776 | 43 | 145 | 22,426 (21,417 to 23,519) | 23,217 (22,032 to 24,155) | 53,162 (50,197 to 57,081) | 43 |

**The worst tail:** a 99th percentile of 61.0 ms for the call, in a run of 10,000 pages, release.

**A mark**, with no hash and nothing marked before, took 6.7 (5.0 to 11.2) ms: 30 machines, one mark each, as its caller sees it.

*nested; AMD EPYC, 16 processors, 31GiB, kernel 6.18.0-boxd6; 2026-12-28T02:04:29Z; `ci/measure/rewind (RUNS=5)`*
<!-- end -->

The last column is one second over the median call. A real loop also has the machine run in between: section 3.

**Bare metal, 2026-12-29, the second session: with the fixed baseline and patches 0005 to 0007: where the time of a mark goes.**

<!-- metal marksteps -->
| us | 100 pages (10 marks) | 1,000 pages (10 marks) | 10,000 pages (10 marks) | 100 pages, one processor of the host (3 marks) | 1,000 pages, one processor of the host (3 marks) | 10,000 pages, one processor of the host (3 marks) |
|---|---|---|---|---|---|---|
| a first look, with the machine stopped | 1,322 (1,131 to 1,535) | 1,364 (1,203 to 1,467) | 1,264 (1,167 to 1,639) | 957 (926 to 966) | 903 (899 to 921) | 909 (898 to 918) |
| the init's stream ends | 0 (0 to 0) | 0 (0 to 0) | 0 (0 to 0) | 0 (0 to 0) | 0 (0 to 1) | 0 (0 to 0) |
| pause | 4 (4 to 5) | 4 (4 to 5) | 4 (4 to 21) | 4 (3 to 4) | 3 (3 to 3) | 4 (3 to 4) |
| settle | 436 (324 to 1,043) | 445 (267 to 738) | 464 (309 to 905) | 302 (289 to 460) | 295 (290 to 296) | 290 (286 to 311) |
| save the state | 390 (260 to 831) | 375 (298 to 538) | 375 (344 to 513) | 232 (231 to 234) | 229 (224 to 230) | 230 (217 to 242) |
| what a rewind compares with | 122 (112 to 146) | 130 (113 to 150) | 131 (117 to 147) | 112 (111 to 120) | 111 (110 to 111) | 111 (110 to 111) |
| **freeze the memory** | 13,660 (9,849 to 16,403) | 13,657 (9,119 to 14,725) | 20,380 (16,124 to 22,780) | 12,423 (11,627 to 14,089) | 12,662 (11,742 to 13,123) | 19,958 (19,929 to 23,317) |
| from the pause on, all of it | 15,048 (10,846 to 17,240) | 14,580 (10,327 to 15,746) | 21,302 (17,181 to 23,935) | 13,073 (12,294 to 14,920) | 13,311 (12,401 to 13,771) | 20,616 (20,579 to 23,975) |
| **the call, as its caller sees it** | 17,015 (12,767 to 19,062) | 16,774 (12,267 to 17,924) | 23,520 (19,066 to 25,845) | 18,059 (17,043 to 19,048) | 18,041 (17,040 to 18,058) | 25,620 (25,054 to 27,000) |

Linux 7.0.0-1021-aws. A VMM with timers in it, which nothing else here was measured with. All marks were in clean series.

*bare, Amazon EC2 c6a.metal; AMD EPYC 7R13 48-Core Processor, 192 processors, 376GiB, kernel 7.0.0-1021-aws; 2026-12-29T15:56:01Z; `RUNS=5 ci/measure/mark-steps run`; measured at commit bf0c25c24fda*
<!-- end -->
Most of a mark is the host module freezing the memory: 13.7 of 17.0 ms at 100 pages, by the medians.

## 3. The fuzz loop against stock Virtax

The same target, seeds and mutations in the same order, with coverage not steering, or the two sides would run different inputs. The baseline starts a new machine from a point for each input, through the public Rust SDK, with machines started ahead of time, disks copied beside the inputs, and at the best of the settings tried: of four by the median in the second session, of two or three in each round in the first and on the nested host.

**Bare metal, 2026-12-29, the second session: with the fixed baseline and patches 0005 to 0007.** All on one host in one session: first stock and the standalone loops in turn, then the loop through the worker, then the runs of 300 s. The control node and the worker were started anew before each run of stock. Every counted run was clean.

<!-- metal fair -->
**Stock Virtax, at each setting**

| At a time / machines | Runs | Inputs a second | Start, ms | Input, ms | Stop, ms | Failures | Writes to the disk a second, all of the run | Load before |
|---|---|---|---|---|---|---|---|---|
| 4/16 | 3 x 30 s | 24.9 (24.1 to 26.0) | 140 (133 to 146) | 22 (20 to 22) | 265 (252 to 267) | 0 | 1,927 (1,903 to 2,168) | 3.2 (1.1 to 3.5) |
| 8/28 | 3 x 30 s | 26.8 (26.3 to 28.5) | 182 (163 to 183) | 24 (21 to 26) | 683 (632 to 684) | 0 | 1,922 (1,899 to 2,011) | 14.2 (4.5 to 26.1) |
| 16/40 | 3 x 30 s | 26.2 (25.2 to 27.0) | 194 (182 to 203) | 25 (23 to 28) | 1,091 (1,023 to 1,104) | 1 | 1,929 (1,912 to 2,085) | 11.8 (7.7 to 18.1) |
| 32/112 | 3 x 30 s | 23.3 (22.3 to 23.6) | 271 (262 to 279) | 31 (31 to 33) | 3,693 (3,516 to 3,826) | 0 | 1,814 (1,747 to 1,852) | 11.4 (9.1 to 13.7) |
| 8/28 | 3 x 120 s | 21.2 (20.8 to 21.3) | 226 (226 to 232) | 27 (26 to 28) | 877 (843 to 879) | 0 | 1,745 (1,711 to 1,803) | 1.1 (1.0 to 1.6) |
| 8/28 | 1 x 300 s | 16.2 | 240 | 22 | 1,035 | 3 | 1,579 | 3.6 |

**The same list of inputs, stock at its best setting**

| Length |  | Machines | Runs | Inputs a second | Times stock | The first 600 inputs, s | Times stock |
|---|---|---|---|---|---|---|---|
| 30 s | stock Virtax, 8/28 |  | 3 | 26.8 (26.3 to 28.5) | 1 | 22.1 (20.5 to 22.3) | 1 |
| 30 s | rewind through the worker, release | 1 | 3 | 51.8 (51.7 to 51.9) | 1.9 (1.8 to 2.0) | 12.8 (12.7 to 12.8) | 1.7 |
| 30 s | rewind, release | 1 | 3 | 89.6 (87.0 to 89.8) | 3.3 (3.1 to 3.4) | 7.9 (7.8 to 7.9) | 2.8 |
| 30 s | rewind, copy-back | 1 | 3 | 168.0 (164.5 to 175.2) | 6.3 (5.8 to 6.7) | 4.9 (4.7 to 4.9) | 4.5 |
| 30 s | rewind through the worker, release | 4 | 3 | 192.8 (188.6 to 193.5) | 7.2 (6.6 to 7.4) |  |  |
| 30 s | rewind, release | 4 | 3 | 331.3 (317.6 to 339.2) | 12.4 (11.1 to 12.9) |  |  |
| 30 s | rewind, copy-back | 4 | 3 | 649.2 (642.3 to 656.0) | 24.2 (22.5 to 24.9) |  |  |
| 30 s | rewind, release | 64 | 1 | 2,211.6 | 82.5 (77.6 to 84.1) |  |  |
| 30 s | rewind, copy-back | 64 | 1 | 6,679.1 | 249.2 (234.4 to 254.0) |  |  |
| 120 s | stock Virtax, 8/28 |  | 3 | 21.2 (20.8 to 21.3) | 1 | 24.3 (24.0 to 24.6) | 1 |
| 120 s | rewind through the worker, release | 1 | 3 | 54.6 (53.1 to 55.0) | 2.6 (2.5 to 2.6) | 12.4 (12.3 to 12.7) | 2.0 |
| 120 s | rewind, release | 1 | 3 | 89.7 (88.8 to 90.6) | 4.2 (4.2 to 4.4) | 7.8 (7.8 to 7.9) | 3.1 |
| 120 s | rewind, copy-back | 1 | 3 | 165.7 (157.5 to 169.7) | 7.8 (7.4 to 8.2) | 4.9 (4.8 to 4.9) | 5.0 |
| 120 s | rewind through the worker, release | 4 | 1 | 192.8 | 9.1 (9.1 to 9.3) |  |  |
| 120 s | rewind, release | 4 | 1 | 334.2 | 15.8 (15.7 to 16.1) |  |  |
| 120 s | rewind, copy-back | 4 | 1 | 673.1 | 31.8 (31.6 to 32.4) |  |  |
| 300 s | stock Virtax, 8/28 |  | 1 | 16.2 | 1 | 21.3 | 1 |
| 300 s | rewind through the worker, release | 1 | 1 | 53.7 | 3.3 (3.3 to 3.3) | 12.1 | 1.8 |
| 300 s | rewind, copy-back | 1 | 1 | 179.5 | 11.1 (11.1 to 11.1) | 4.9 | 4.3 |

Times stock: the ratio of the medians, and behind it the lowest run of ours to the highest of stock, and the other way round. The first 600 inputs are the same ones on both sides, counted when all of them are done, between the two lines, about a second apart, that a run prints around that; only for one rewound machine, as others have other inputs.

**Through the worker** is the like-for-like row: stock and it both go through the public SDK, the control node and the worker, with the same harness and the same way of an input into the machine and back; stock starts a machine from a point for each input, it rewinds one. The worker's rewinds are in release mode, its only one, so there is no copy-back row. The other rewound loops drive a VMM of their own, with no worker, and give the input through shared memory. Its medians with one machine: input and answer 10.3 (10.1 to 10.6) ms, the rewind as its caller sees it 5.1 (4.9 to 5.2) ms, the machine held still 4.3 (4.1 to 4.4) ms of that.

*bare, Amazon EC2 c6a.metal; AMD EPYC 7R13 48-Core Processor, 192 processors, 376GiB, kernel 7.0.0-1021-aws; 2026-12-29T14:18:44Z; `RUNS=3 MACHINES=1,4 ci/measure/fair block ~/last/measure-bundle/targets/valkey ~/last/measure-bundle/targets/valkey-stock targets/valkey/seeds ~/last/measure-logs/fair-runs`; measured at commit bf0c25c24fda; 1 result lines of runs that were not clean left out*

*bare, Amazon EC2 c6a.metal; AMD EPYC 7R13 48-Core Processor, 192 processors, 376GiB, kernel 7.0.0-1021-aws; starts from 2026-12-29T15:07:23Z to 2026-12-29T15:07:33Z; `RUNS=3 MACHINES=1,4 ci/measure/public with ~/last/measure-programs ci/measure/fair worker ~/last/measure-bundle/targets/valkey-stock targets/valkey/seeds ~/last/measure-logs/worker-runs`; measured at commit bf0c25c24fda*

*bare, Amazon EC2 c6a.metal; AMD EPYC 7R13 48-Core Processor, 192 processors, 376GiB, kernel 7.0.0-1021-aws; 2026-12-29T15:26:30Z; `RUNS=5 ci/measure/fair pair ~/last/measure-bundle/targets/valkey ~/last/measure-bundle/targets/valkey-stock targets/valkey/seeds ~/last/measure-logs/pair-runs ~/last/measure-logs/fair.log`; measured at commit bf0c25c24fda*
<!-- end -->

**The ratios to quote are those of 30 s, the like-for-like one first: 1.9 times stock for one machine rewound through the worker, 7.2 times for four.** **The standalone loop, with no worker, over runs of 30 s:** 3.3 times for one rewound machine with release and 6.3 with copy-back, 12.4 and 24.2 times for four. One rewound machine runs one input at a time; stock at its best ran eight.

- **Stock still slows down inside a run**, with the fix too, so the ratio grows with the length: through the worker with one machine 1.9 times over 30 s, 2.6 over 120 s and 3.3 over 300 s. The first two are of three runs a side, the last of one, in which 3 of stock's inputs failed (Virtax's [#3073](https://github.com/boxd-sh/virtax/issues/3073)). A failed input counts as run in stock's rate, so the few there are raise stock's figure and not ours. In the three runs of 30 s stock did 30 to 33 inputs a second in the first 5 s and 25 to 27 in the last 10 s (33.3, 31.5 and 30.2, then 26.9, 25.5 and 25.2); in the run of 300 s, 31.7 in the first 5 s and 8.5 in the last 60 s. These are from the lines, about a second apart, that a run prints, with a straight line between two of them, and the last window ends at the run's closing `total:` line.
- **One run of stock was left out:** of 120 s, with one failed input ([#3073](https://github.com/boxd-sh/virtax/issues/3073) too). It was not clean at its end by the rule above; the log does not say for which part of the rule. It was the fastest of the four, 22.6 inputs a second. With it no ratio of medians at 120 s would change by more than 0.1.
- **The disk was not at its limit on average:** stock's runs had some 1,600 to 1,900 writes a second (medians), of 16,000 that the volume allows. Peaks were not looked at.
- The setting 8/28 was the best at 30 s and was then taken for 120 and 300 s; the others were not tried at those lengths.

**Bare metal, 2026-12-28, before the baseline fix and before 0005; the ratios are replaced by those above**

<!-- bare loop -->
**valkey**, no feedback: 5 rounds, 30 s for each run

|  | Machines | Inputs a second | To the baseline, round by round |
|---|---|---|---|
| stock Virtax, the best of its settings |  | 14.5 (12.3 to 23.2) | 1 |
| rewind, release | 1 | 89.6 (87.6 to 91.0) | 6.2 (3.9 to 7.4) |
| rewind, copy-back | 1 | 170.7 (166.7 to 171.0) | 11.8 (7.4 to 13.9) |
| rewind, release | 4 | 331.3 (330.4 to 339.4) | 23.4 (14.3 to 26.9) |
| rewind, copy-back | 4 | 642.7 (634.7 to 657.4) | 43.8 (27.8 to 51.7) |

*bare, Amazon EC2 c6a.metal; AMD EPYC 7R13 48-Core Processor, 192 processors, 376GiB, kernel 7.0.0-1021-aws; 2026-12-28T21:44:58Z; `RUNS=5 SECONDS_EACH=30 ci/measure/loop baseline ~/measure-bundle/targets/valkey ~/measure-bundle/targets/valkey-stock targets/valkey/seeds`*

**module**, no feedback: 5 rounds, 30 s for each run

|  | Machines | Inputs a second | To release, round by round |
|---|---|---|---|
| rewind, release | 1 | 132.9 (132.6 to 135.7) | 1.0 (1.0 to 1.0) |
| rewind, copy-back | 1 | 269.1 (249.4 to 272.0) | 2.0 (1.9 to 2.1) |
| rewind, release | 4 | 481.7 (477.2 to 488.5) | 1.0 (1.0 to 1.0) |
| rewind, copy-back | 4 | 1,003.3 (883.6 to 1,037.0) | 2.1 (1.9 to 2.1) |

*bare, Amazon EC2 c6a.metal; AMD EPYC 7R13 48-Core Processor, 192 processors, 376GiB, kernel 7.0.0-1021-aws; 2026-12-28T22:58:43Z; `RUNS=5 SECONDS_EACH=30 KERNEL=~/measure-bundle/targets/bzImage-module ci/measure/loop blind module ~/measure-bundle/targets/module targets/module/seeds`*
<!-- end -->

**The ratios of the first session are too kind to us.** Stock Virtax gets slower from run to run on this host. So we also ran it with the control node and the worker started anew before every single run: `ROUNDS=1 SECONDS_EACH=30 STOCK=8/28 MACHINES= fuzz/bin/bench`, five runs, and five with `STOCK=32/112`, on 2026-12-28 from 23:23 to 23:34 UTC. It did 22.0 (21.5 to 23.2) inputs a second with 8 machines at a time and 21.3 (20.9 to 22.2) with 32 at a time. To those 22.0, over runs of 30 s, we quoted 4.0 times for one rewound machine with release and 7.8 with copy-back, 15 and 30 times for four: the medians of the `whole loop` table below over 22.0, not measured round by round. The second session replaces those ratios.

What is weak about the 22.0:

- **These runs were not checked clean.** They did not go through `ci/measure`, so nothing looked at what else the host was doing. The load average just before the runs with 8 at a time was 8 to 15. A busy host would make stock slower, and so favour us.
- **Stock slows down inside each run too.** With 8 at a time, all five runs began at 41 to 47 inputs a second and ended at 13 to 17. To stop a machine took 3.9 to 4.4 s (the medians of the five runs), with a 99th percentile of 21.6 to 22.8 s. So the 22.0 is a mean over 30 s, and the ratio depends on the length of the run. No other length was measured in that session.
- **Part of that is our baseline, so the 22.0 was too low and our ratios to it too high.** With the fix the second session had 26.8 at the same setting. The baseline limited how many machines start, wait or run an input, but not those being stopped, so they piled up: stops that ended in the first 5 s of a run had taken 1.2 s, and in the last 5 s 11.9 s (the median of each second, averaged over the five runs; from [`fresh.log`](measurements/logs/2026-12-28-bare-metal-whole-host/fresh.log)). Limiting them too made stock about 27% faster on another host, by the medians: nested, 8 processors, 16 at a time, 40 machines of 256 MiB, 25 s for each run, the worker started anew before each. Three runs without the limit did 22.7, 23.5 and 25.0 a second, and three with it 29.7, 29.8 and 30.9. They were made on 2026-12-29, the last ended at 02:38 UTC, each by `fuzz/bin/run stock DIRECTORY --seeds targets/valkey/seeds --seconds 25 --budget-ms 20000 --parallel 16 --machines 40`; the build had switches for the limit, the smaller guest and the work left out that are not in this repository, and neither are the logs. In those runs the guests did no work with an input, so they say how fast stock starts and stops machines, not what it does in the fuzz loop. The baseline here now has the limit; every number of stock from the first session and from the nested host is from before.
- **Stock also gets slower from run to run on one worker, and a new start of the worker undoes it** (Virtax's [#3072](https://github.com/boxd-sh/virtax/issues/3072)). That is from a separate check, in no table here, with one try of each. Just before the runs above, on the host as all of `ci/measure` had left it, stock did 16.3, 5.5 and 16.0 inputs a second in three runs. With the worker alone started anew it did 22.3, and 12.7 in the next run; with the control node and the worker, 22.5, and then 13.8. In three of these seven runs one input failed. Each was `ROUNDS=1 SECONDS_EACH=30 STOCK=8/28 MACHINES= fuzz/bin/bench`, as above, and the last ended at 23:23 UTC on 2026-12-28; the log is not in this repository.

**Does stock get slower from run to run?** At 8 at a time yes, and a new start undoes it ([#3072](https://github.com/boxd-sh/virtax/issues/3072)); at 2 at a time little. Second session, with the fixed baseline, on one worker, and then after a new start of it and of the control node. One try. The rule for a clean run does not list machines or disks left over; by the worker's journal each run dropped as many volumes as it opened, where the journal is whole (it lost lines in runs 3 and 4 at 8 at a time). At 8 at a time one input failed in run 3 and one in run 5 ([#3073](https://github.com/boxd-sh/virtax/issues/3073)). What grows from run to run is the time to start and to stop a machine (at 8 at a time, medians of 195 and 704 ms in run 1, 312 and 1,280 ms in run 6). Inputs a second:

<!-- metal series -->
| At a time / machines |  | Run 1 | Run 2 | Run 3 | Run 4 | Run 5 | Run 6 | After a new start |
|---|---|---|---|---|---|---|---|---|
| 2/8 | inputs a second | 17.1 | 17.0 | 16.7 | 16.4 | 16.6 | 16.1 | 16.9 |
| 2/8 | start, ms | 103 | 104 | 106 | 108 | 108 | 110 | 104 |
| 2/8 | stop, ms | 192 | 198 | 202 | 206 | 205 | 210 | 199 |
| 8/28 | inputs a second | 25.0 | 23.9 | 20.3 | 15.4 | 15.7 | 15.3 | 25.1 |
| 8/28 | start, ms | 195 | 203 | 270 | 438 | 283 | 312 | 195 |
| 8/28 | stop, ms | 704 | 777 | 931 | 1,117 | 1,049 | 1,280 | 733 |

30 s for each run. All were clean.

*bare, Amazon EC2 c6a.metal; AMD EPYC 7R13 48-Core Processor, 192 processors, 376GiB, kernel 7.0.0-1021-aws; 2026-12-29T15:37:10Z; `RUNS=1 ci/measure/fair series ~/last/measure-bundle/targets/valkey-stock targets/valkey/seeds ~/last/measure-logs/series-runs`; measured at commit bf0c25c24fda*
<!-- end -->

**Up to 64 rewound machines on the same host, in the first session**, with the control node and the worker started anew before each round, and stock also tried with 32 at a time. Five rounds, from 2026-12-28 23:34 to 2026-12-29 00:17 UTC; the last two were on 2026-12-29:

<!-- whole loop -->
**valkey**, no feedback: 5 rounds, 30 s for each run

|  | Machines | Inputs a second | To the baseline, round by round |
|---|---|---|---|
| stock Virtax, the best of its settings |  | 18.0 (17.1 to 18.9) | 1 |
| rewind, release | 1 | 89.0 (87.5 to 91.3) | 5.1 (4.8 to 5.2) |
| rewind, copy-back | 1 | 171.0 (167.1 to 174.9) | 9.7 (9.0 to 10.0) |
| rewind, release | 4 | 331.0 (326.1 to 338.3) | 18.8 (17.5 to 19.6) |
| rewind, copy-back | 4 | 650.2 (629.0 to 666.6) | 36.4 (34.4 to 37.5) |
| rewind, release | 64 | 2,222.6 (2,186.8 to 2,242.6) | 124.6 (117.9 to 127.9) |
| rewind, copy-back | 64 | 6,646.9 (6,586.8 to 6,723.2) | 373.5 (348.6 to 385.2) |

*bare, Amazon EC2 c6a.metal; AMD EPYC 7R13 48-Core Processor, 192 processors, 376GiB, kernel 7.0.0-1021-aws; starts from 2026-12-28T23:34:18Z to 2026-12-29T00:09:03Z; `RUNS=1 SECONDS_EACH=30 WHOLE_HOST=yes ci/measure/loop baseline ~/measure-bundle/targets/valkey ~/measure-bundle/targets/valkey-stock targets/valkey/seeds`*
<!-- end -->

Here and in the second session, the ratios for 64 machines compare many rewound machines with the best that stock did at any setting we tried: 2, 8 and 32 at a time in the first session, 4, 8, 16 and 32 in the second; 32 was no faster than 8 in either. To the 22.0 above, with all that is weak about it, they are 101 (release) and 302 (copy-back). They say how far each side got on this host at any setting we tried, not how much faster one rewind is.

**Nested**

<!-- nested loop -->
**valkey**, no feedback: 5 rounds, 30 s for each run

|  | Machines | Inputs a second | To the baseline, round by round |
|---|---|---|---|
| stock Virtax, the best of its settings |  | 8.4 (7.4 to 8.9) | 1 |
| rewind, release | 1 | 18.4 (17.8 to 18.6) | 2.2 (2.1 to 2.4) |
| rewind, copy-back | 1 | 46.5 (42.3 to 46.8) | 5.5 (4.8 to 6.3) |
| rewind, release | 4 | 39.7 (38.6 to 40.9) | 4.7 (4.3 to 5.4) |
| rewind, copy-back | 4 | 95.5 (89.7 to 98.6) | 10.9 (10.7 to 12.6) |

*nested; AMD EPYC, 16 processors, 31GiB, kernel 6.18.0-boxd6; 2026-12-28T02:23:43Z; `SECONDS_EACH=30 ci/measure/loop baseline ~/measure-bundle/targets/valkey ~/measure-bundle/targets/valkey-stock targets/valkey/seeds (RUNS=5)`*

**module**, no feedback: 5 rounds, 30 s for each run

|  | Machines | Inputs a second | To release, round by round |
|---|---|---|---|
| rewind, release | 1 | 34.9 (34.4 to 35.2) | 1.0 (1.0 to 1.0) |
| rewind, copy-back | 1 | 142.1 (136.3 to 144.8) | 4.1 (3.9 to 4.1) |
| rewind, release | 4 | 108.1 (106.3 to 109.8) | 1.0 (1.0 to 1.0) |
| rewind, copy-back | 4 | 407.5 (398.0 to 409.3) | 3.8 (3.7 to 3.8) |

*nested; AMD EPYC, 16 processors, 31GiB, kernel 6.18.0-boxd6; 2026-12-28T04:02:48Z; `SECONDS_EACH=30 KERNEL=~/measure-bundle/targets/bzImage-module ci/measure/loop blind module ~/measure-bundle/targets/module targets/module/seeds (RUNS=5)`*
<!-- end -->

Not the same on both sides: ours runs on a standalone VMM with no worker, but for the rows that say "through the worker", and gets further down the list of inputs in the same time. Of four rewound machines, three have other mutations. The kernel-module target has no baseline, as its kernel would have to replace the worker's.

### Where an input's time goes

One machine, microseconds: the median of a run's inputs, as median (lowest to highest) over the runs, and behind it the mean. `run` is the guest at work, page faults on the pages given back included; `pages` is how many were written (release) or changed (copy-back).

**Bare metal, 2026-12-28, before the baseline fix and before 0005; not measured again**

<!-- bare phases -->
| us, median / mean | valkey, release | valkey, copy-back | module, release | module, copy-back |
|---|---|---|---|---|
| input | 10 (9 to 11) / 10 | 0 (0 to 0) / 0 | 8 (8 to 9) / 8 | 0 (0 to 0) / 0 |
| run | 5,386 (5,301 to 5,500) / 7,961 | 1,174 (1,150 to 1,202) / 3,658 | 3,406 (3,328 to 3,462) / 5,385 | 805 (788 to 832) / 2,198 |
| pause | 20 (20 to 21) / 20 | 19 (19 to 20) / 19 | 20 (19 to 20) / 20 | 19 (19 to 21) / 19 |
| release | 1,864 (1,717 to 1,885) / 2,449 | 833 (810 to 838) / 1,530 | 1,019 (1,004 to 1,027) / 1,401 | 681 (670 to 703) / 845 |
| devices | 253 (249 to 265) / 269 | 245 (243 to 247) / 264 | 249 (244 to 250) / 261 | 239 (236 to 245) / 250 |
| cpu | 23 (23 to 23) / 24 | 27 (26 to 28) / 28 | 23 (22 to 23) / 23 | 27 (27 to 27) / 27 |
| resume | 111 (109 to 112) / 114 | 111 (109 to 112) / 114 | 108 (108 to 112) / 111 | 109 (108 to 111) / 112 |
| order | 191 (183 to 206) / 221 | 136 (134 to 138) / 157 | 161 (155 to 163) / 180 | 128 (123 to 131) / 146 |
| pages, a count | 569 (562 to 574) / 780 | 330 (327 to 333) / 534 | 299 (295 to 302) / 446 | 216 (213 to 217) / 268 |
| kept, a count | 0 (0 to 0) / 0 | 1,500 (1,500 to 1,500) / 1,489 | 0 (0 to 0) / 0 | 1,500 (1,500 to 1,500) / 1,489 |
| **the rewind, sum of a run's medians** | 2,462 (2,301 to 2,479) | 1,370 (1,346 to 1,382) | 1,580 (1,560 to 1,584) | 1,207 (1,187 to 1,234) |
| **the machine's own run, of the mean input** | 72% | 63% | 73% | 61% |

*bare, Amazon EC2 c6a.metal; AMD EPYC 7R13 48-Core Processor, 192 processors, 376GiB, kernel 7.0.0-1021-aws; 2026-12-28T21:44:58Z; `RUNS=5 SECONDS_EACH=30 ci/measure/loop baseline ~/measure-bundle/targets/valkey ~/measure-bundle/targets/valkey-stock targets/valkey/seeds`*

*bare, Amazon EC2 c6a.metal; AMD EPYC 7R13 48-Core Processor, 192 processors, 376GiB, kernel 7.0.0-1021-aws; 2026-12-28T22:58:43Z; `RUNS=5 SECONDS_EACH=30 KERNEL=~/measure-bundle/targets/bzImage-module ci/measure/loop blind module ~/measure-bundle/targets/module targets/module/seeds`*
<!-- end -->

**Nested**

<!-- nested phases -->
| us, median / mean | valkey, release | valkey, copy-back | module, release | module, copy-back |
|---|---|---|---|---|
| input | 16 (15 to 17) / 19 | 0 (0 to 0) / 0 | 15 (14 to 16) / 18 | 0 (0 to 0) / 0 |
| run | 25,478 (25,314 to 25,716) / 49,301 | 3,169 (3,130 to 3,552) / 18,551 | 15,992 (15,838 to 16,283) / 24,860 | 1,091 (1,020 to 1,145) / 4,833 |
| pause | 54 (52 to 54) / 55 | 40 (38 to 44) / 41 | 47 (46 to 50) / 50 | 36 (34 to 36) / 38 |
| release | 2,264 (2,183 to 2,407) / 3,502 | 1,235 (1,131 to 1,710) / 2,109 | 1,510 (1,393 to 1,557) / 2,325 | 800 (758 to 929) / 1,130 |
| devices | 596 (585 to 599) / 612 | 428 (402 to 511) / 462 | 523 (504 to 553) / 551 | 385 (373 to 407) / 417 |
| cpu | 35 (33 to 35) / 38 | 32 (31 to 40) / 36 | 32 (30 to 35) / 37 | 34 (34 to 35) / 37 |
| resume | 116 (109 to 123) / 126 | 92 (90 to 116) / 105 | 109 (103 to 114) / 125 | 89 (86 to 93) / 102 |
| order | 455 (442 to 463) / 473 | 321 (307 to 349) / 349 | 414 (393 to 429) / 434 | 280 (277 to 289) / 306 |
| pages, a count | 552 (537 to 556) / 912 | 323 (316 to 327) / 570 | 321 (318 to 324) / 494 | 217 (213 to 230) / 271 |
| kept, a count | 0 (0 to 0) / 0 | 1,500 (1,500 to 1,500) / 1,461 | 0 (0 to 0) / 0 | 1,500 (1,500 to 1,500) / 1,481 |
| **the rewind, sum of a run's medians** | 3,493 (3,446 to 3,642) | 2,146 (2,001 to 2,770) | 2,653 (2,475 to 2,726) | 1,615 (1,564 to 1,786) |
| **the machine's own run, of the mean input** | 91% | 86% | 88% | 70% |

*nested; AMD EPYC, 16 processors, 31GiB, kernel 6.18.0-boxd6; 2026-12-28T02:23:43Z; `SECONDS_EACH=30 ci/measure/loop baseline ~/measure-bundle/targets/valkey ~/measure-bundle/targets/valkey-stock targets/valkey/seeds (RUNS=5)`*

*nested; AMD EPYC, 16 processors, 31GiB, kernel 6.18.0-boxd6; 2026-12-28T04:02:48Z; `SECONDS_EACH=30 KERNEL=~/measure-bundle/targets/bzImage-module ci/measure/loop blind module ~/measure-bundle/targets/module targets/module/seeds (RUNS=5)`*
<!-- end -->

### With coverage steering

A real campaign keeps what opens new edges. No two runs then have the same inputs, so a ratio here is weaker than one above. Stock Virtax has no column: its loop runs several inputs at a time and takes no feedback.

**Bare metal, 2026-12-28, before the baseline fix and before 0005; not measured again**

<!-- bare feedback -->
| Target | Machines | Runs | Release, inputs a second | Copy-back | Medians, copy-back to release |
|---|---|---|---|---|---|
| valkey | 1 | 5 x 60 s | 52.0 (51.4 to 66.5) | 68.9 (58.0 to 82.0) | 1.3 |
| valkey | 4 | 5 x 60 s | 213.5 (195.3 to 232.2) | 270.2 (252.6 to 286.1) | 1.3 |

*bare, Amazon EC2 c6a.metal; AMD EPYC 7R13 48-Core Processor, 192 processors, 376GiB, kernel 7.0.0-1021-aws; 2026-12-28T22:10:39Z; `RUNS=5 ci/measure/loop feedback valkey ~/measure-bundle/targets/valkey targets/valkey/seeds`*
<!-- end -->

**Nested**

<!-- nested feedback -->
| Target | Machines | Runs | Release, inputs a second | Copy-back | Medians, copy-back to release |
|---|---|---|---|---|---|
| valkey | 1 | 5 x 60 s | 19.4 (18.5 to 20.2) | 30.1 (25.7 to 35.2) | 1.6 |
| valkey | 4 | 5 x 60 s | 37.9 (37.0 to 44.6) | 87.2 (82.9 to 91.6) | 2.3 |

*nested; AMD EPYC, 16 processors, 31GiB, kernel 6.18.0-boxd6; 2026-12-28T02:49:08Z; `ci/measure/loop feedback valkey ~/measure-bundle/targets/valkey targets/valkey/seeds (RUNS=5)`*
<!-- end -->

## 4. `vx machine rewind`

The public command, through the control API, the worker and the VMM, with some 2 MiB written before each.

The README shows the output of one more run, which is in no table here: on the host of the nested table, on 2026-12-28 between 05:55 and 06:01 UTC, with campaigns running beside it. [`video/s0`](video/s0) marked a machine with `vx machine mark $M --hash`, changed it from its console and put it back with `vx machine rewind $M --hash`, which said that 2.2 MiB were put back and that the machine was held still 4.0 ms. It is a single run, and its log is not in this repository.

**Bare metal, 2026-12-29, the second session: with the fixed baseline and patches 0005 to 0007**

<!-- metal public -->
| us | Median | p99 |
|---|---|---|
| `vx machine rewind`, the whole command | 10,221 (9,949 to 10,347) | 11,708 (11,441 to 12,090) |
| of it, the machine held still | 4,535 (4,527 to 4,618) | 5,101 (5,078 to 5,801) |
| `vx machine get`, which does nothing | 8,164 (8,102 to 8,199) |  |

5 runs of 100 rewinds, 1,170 pages back each time (median).

*bare, Amazon EC2 c6a.metal; AMD EPYC 7R13 48-Core Processor, 192 processors, 376GiB, kernel 7.0.0-1021-aws; 2026-12-29T16:01:32Z; `RUNS=5 ci/measure/public ~/last/measure-programs`; measured at commit bf0c25c24fda*
<!-- end -->

**Bare metal, 2026-12-28, before the baseline fix and before 0005**

<!-- bare public -->
| us | Median | p99 |
|---|---|---|
| `vx machine rewind`, the whole command | 10,068 (9,766 to 10,206) | 11,460 (11,000 to 11,665) |
| of it, the machine held still | 4,348 (4,055 to 4,492) | 5,042 (4,639 to 5,060) |
| `vx machine get`, which does nothing | 8,319 (8,210 to 8,364) |  |

5 runs of 100 rewinds, 1,156 pages back each time (median).

*bare, Amazon EC2 c6a.metal; AMD EPYC 7R13 48-Core Processor, 192 processors, 376GiB, kernel 7.0.0-1021-aws; 2026-12-28T22:40:49Z; `RUNS=5 ci/measure/public ~/measure-programs`*
<!-- end -->

**Nested**

<!-- nested public -->
| us | Median | p99 |
|---|---|---|
| `vx machine rewind`, the whole command | 12,741 (11,558 to 13,312) | 19,533 (15,504 to 20,680) |
| of it, the machine held still | 4,423 (4,171 to 4,609) | 9,665 (6,495 to 12,581) |
| `vx machine get`, which does nothing | 10,707 (10,361 to 11,212) |  |

5 runs of 100 rewinds, 1,184 pages back each time (median).

*nested; AMD EPYC, 16 processors, 31GiB, kernel 6.18.0-boxd6; 2026-12-28T03:19:26Z; `ci/measure/public ~/measure-programs (RUNS=5)`*
<!-- end -->

## 5. What the oracle costs

At 1,000 pages, release. The hash is over the machine's whole 1 GiB.

**Bare metal, 2026-12-29, the second session: with the fixed baseline and patches 0005 to 0007**

<!-- metal oracle -->
|  | Runs x rewinds | The call, us | Exact |
|---|---|---|---|
| no hash | 5 x 200 | 3,432 (3,408 to 3,529) | not looked at |
| every rewind hashed | 5 x 200 | 81,711 (81,555 to 81,966) | 1000 of 1000 |

**A look by the oracle costs 78 ms** (the difference of the medians). At one rewind in 100 that is 783 us a rewind. At one rewind in 1,000 that is 78 us a rewind.

*bare, Amazon EC2 c6a.metal; AMD EPYC 7R13 48-Core Processor, 192 processors, 376GiB, kernel 7.0.0-1021-aws; 2026-12-29T16:18:00Z; `RUNS=5 ci/measure/oracle`; measured at commit bf0c25c24fda*
<!-- end -->

**Bare metal, 2026-12-28, before the baseline fix and before 0005**

<!-- bare oracle -->
|  | Runs x rewinds | The call, us | Exact |
|---|---|---|---|
| no hash | 5 x 200 | 3,403 (3,225 to 3,656) | not looked at |
| every rewind hashed | 5 x 200 | 81,553 (81,353 to 81,645) | 1000 of 1000 |

**A look by the oracle costs 78 ms** (the difference of the medians). At one rewind in 100 that is 782 us a rewind. At one rewind in 1,000 that is 78 us a rewind.

*bare, Amazon EC2 c6a.metal; AMD EPYC 7R13 48-Core Processor, 192 processors, 376GiB, kernel 7.0.0-1021-aws; 2026-12-28T22:41:49Z; `RUNS=5 ci/measure/oracle`*
<!-- end -->

**Nested**

<!-- nested oracle -->
|  | Runs x rewinds | The call, us | Exact |
|---|---|---|---|
| no hash | 5 x 200 | 4,516 (4,298 to 5,031) | not looked at |
| every rewind hashed | 5 x 200 | 87,342 (87,235 to 88,257) | 1000 of 1000 |

**A look by the oracle costs 83 ms** (the difference of the medians). At one rewind in 100 that is 828 us a rewind. At one rewind in 1,000 that is 83 us a rewind.

*nested; AMD EPYC, 16 processors, 31GiB, kernel 6.18.0-boxd6; 2026-12-28T03:22:40Z; `ci/measure/oracle (RUNS=5)`*
<!-- end -->

## 6. What the page view costs

Being told which pages a rewind put back, against the same rewind without it, in pairs.

**Bare metal, 2026-12-29, the second session: with the fixed baseline and patches 0005 to 0007**

<!-- metal view -->
| Pages written | Which lie | Runs of pages | Machines x pairs | Not asked, us | Asked, us | More, median of the pairs, us |
|---|---|---|---|---|---|---|
| 100 | one long run | 54 | 20 x 50 | 962 (915 to 1,034) | 970 (920 to 1,038) | 4 (-7 to 19) |
| 1,000 | one long run | 54 | 20 x 50 | 3,384 (3,097 to 3,544) | 3,394 (3,103 to 3,597) | 18 (-19 to 58) |
| 10,000 | one long run | 68 | 20 x 10 | 25,846 (24,973 to 27,998) | 25,856 (24,902 to 27,973) | 22 (-264 to 604) |
| 1,000 | each alone | 1,043 | 20 x 50 | 3,556 (3,381 to 3,932) | 3,662 (3,523 to 4,007) | 92 (34 to 161) |
| 5,000 | each alone | 5,055 | 20 x 10 | 14,444 (14,105 to 16,117) | 14,848 (14,477 to 16,288) | 414 (148 to 662) |

*bare, Amazon EC2 c6a.metal; AMD EPYC 7R13 48-Core Processor, 192 processors, 376GiB, kernel 7.0.0-1021-aws; 2026-12-29T16:23:06Z; `RUNS=5 ci/measure/view 50`; measured at commit bf0c25c24fda*
<!-- end -->

**Bare metal, 2026-12-28, before the baseline fix and before 0005**

<!-- bare view -->
| Pages written | Which lie | Runs of pages | Machines x pairs | Not asked, us | Asked, us | More, median of the pairs, us |
|---|---|---|---|---|---|---|
| 100 | one long run | 56 | 20 x 50 | 960 (919 to 1,050) | 966 (925 to 1,057) | 6 (2 to 16) |
| 1,000 | one long run | 58 | 20 x 50 | 3,316 (3,206 to 3,528) | 3,329 (3,189 to 3,562) | -4 (-38 to 51) |
| 10,000 | one long run | 71 | 20 x 10 | 25,860 (24,569 to 27,564) | 25,830 (24,482 to 27,888) | 78 (-111 to 401) |
| 1,000 | each alone | 1,045 | 20 x 50 | 3,536 (3,429 to 3,711) | 3,631 (3,496 to 3,858) | 103 (67 to 168) |
| 5,000 | each alone | 5,056 | 20 x 10 | 14,462 (14,023 to 15,171) | 14,806 (14,347 to 15,394) | 360 (268 to 518) |

*bare, Amazon EC2 c6a.metal; AMD EPYC 7R13 48-Core Processor, 192 processors, 376GiB, kernel 7.0.0-1021-aws; 2026-12-28T22:45:28Z; `RUNS=5 ci/measure/view 50`*
<!-- end -->

**Nested**

<!-- nested view -->
| Pages written | Which lie | Runs of pages | Machines x pairs | Not asked, us | Asked, us | More, median of the pairs, us |
|---|---|---|---|---|---|---|
| 100 | one long run | 60 | 20 x 50 | 1,587 (1,300 to 4,415) | 1,574 (1,323 to 4,281) | 0 (-81 to 65) |
| 1,000 | one long run | 76 | 20 x 50 | 4,470 (3,945 to 6,468) | 4,426 (3,933 to 7,133) | 20 (-147 to 126) |
| 10,000 | one long run | 114 | 20 x 10 | 26,442 (23,906 to 34,088) | 27,872 (23,657 to 37,329) | 554 (-1,944 to 7,118) |
| 1,000 | each alone | 1,062 | 20 x 50 | 4,597 (4,088 to 6,479) | 4,760 (4,164 to 6,771) | 90 (-55 to 188) |
| 5,000 | each alone | 5,096 | 20 x 10 | 14,614 (14,070 to 21,479) | 16,020 (14,112 to 20,590) | 712 (-644 to 3,968) |

*nested; AMD EPYC, 16 processors, 31GiB, kernel 6.18.0-boxd6; 2026-12-28T03:27:58Z; `ci/measure/view 50 (RUNS=5)`*
<!-- end -->

## 7. What the TLB flush is for

Copy-back unmaps nothing, so nothing has the processor forget the translations it used after the mark; the mode asks KVM for that. A program in the guest shows another page at one address in each round and looks at it after each rewind. Without the flush its oracle's hashes are still equal: the hashes do not see a TLB.

**On bare-metal AMD one guest found a fault without the flush.** In the second session, of the four runs without it, the one with the machine free to move and 100 us of wait ended after 1,582 rewinds: the guest found its memory torn. It was one run, not made again; in the first session the same setting did 2,000 rewinds with no fault. That is one of eight runs without the flush over both sessions, and none of the four with the machine kept on one processor. With the flush none of eight had a fault. On Intel see [section 12](#12-on-an-intel-host-nested).

**Bare metal, 2026-12-29, the second session: with the fixed baseline and patches 0005 to 0007**

<!-- metal tlb -->
| Flush asked for | Runs on | Wait after the port, us | Rewinds done | KVM's flushes, second half | What the guest found |
|---|---|---|---|---|---|
| yes | any | 5000 | 2000 of 2000 | 1000 | no fault |
| no | any | 5000 | 2000 of 2000 | 0 | no fault |
| yes | one processor of the host | 5000 | 2000 of 2000 | 1000 | no fault |
| no | one processor of the host | 5000 | 2000 of 2000 | 0 | no fault |
| yes | any | 100 | 2000 of 2000 | 1000 | no fault |
| no | any | 100 | 1582 of 2000 | - | the guest found its memory torn: byte 0x3 |
| yes | one processor of the host | 100 | 2000 of 2000 | 1000 | no fault |
| no | one processor of the host | 100 | 2000 of 2000 | 0 | no fault |

*bare, Amazon EC2 c6a.metal; AMD EPYC 7R13 48-Core Processor, 192 processors, 376GiB, kernel 7.0.0-1021-aws; 2026-12-29T16:21:33Z; `RUNS=5 ci/measure/tlb 2000`; measured at commit bf0c25c24fda*
<!-- end -->

**Bare metal, 2026-12-28, before the baseline fix and before 0005**

<!-- bare tlb -->
| Flush asked for | Runs on | Wait after the port, us | Rewinds done | KVM's flushes, second half | What the guest found |
|---|---|---|---|---|---|
| yes | any | 5000 | 2000 of 2000 | 1000 | no fault |
| no | any | 5000 | 2000 of 2000 | 0 | no fault |
| yes | one processor of the host | 5000 | 2000 of 2000 | 1000 | no fault |
| no | one processor of the host | 5000 | 2000 of 2000 | 0 | no fault |
| yes | any | 100 | 2000 of 2000 | 1000 | no fault |
| no | any | 100 | 2000 of 2000 | 0 | no fault |
| yes | one processor of the host | 100 | 2000 of 2000 | 1000 | no fault |
| no | one processor of the host | 100 | 2000 of 2000 | 0 | no fault |

*bare, Amazon EC2 c6a.metal; AMD EPYC 7R13 48-Core Processor, 192 processors, 376GiB, kernel 7.0.0-1021-aws; 2026-12-28T22:47:48Z; `RUNS=5 ci/measure/tlb`*
<!-- end -->

**Nested**

<!-- nested tlb -->
| Flush asked for | Runs on | Wait after the port, us | Rewinds done | KVM's flushes, second half | What the guest found |
|---|---|---|---|---|---|
| yes | any | 5000 | 2000 of 2000 | 1000 | no fault |
| no | any | 5000 | 2000 of 2000 | 0 | no fault |
| yes | one processor of the host | 5000 | 2000 of 2000 | 1000 | no fault |
| no | one processor of the host | 5000 | 2000 of 2000 | 0 | no fault |
| yes | any | 100 | 2000 of 2000 | 1000 | no fault |
| no | any | 100 | 2000 of 2000 | 0 | no fault |
| yes | one processor of the host | 100 | 2000 of 2000 | 1000 | no fault |
| no | one processor of the host | 100 | 2000 of 2000 | 0 | no fault |

*nested; AMD EPYC, 16 processors, 31GiB, kernel 6.18.0-boxd6; 2026-12-28T03:37:18Z; `ci/measure/tlb (RUNS=5)`*
<!-- end -->

## 8. The module's batched release

`patches/0021` against the release's own host module, loaded in turn on the same host, in release mode. This guest's pages follow each other, which is what the patch is good at. Pages that each lie alone get slower by it, by 3 to 15%: that is from an earlier run of 2026-12-27 of the module alone in a guest, nested, which is in the patch's header. By our notes these were medians of 21, in ns a page for 1,000 lone pages: 1,318 with the release's module and 1,354 with the patch where the calls were joined, 1,788 and 1,734 against 2,060 and 1,805 with a call for each page. Neither its command nor a log was kept, and it was not measured again here. All other tables here are with the stock module.

**Bare metal, 2026-12-28, before the baseline fix and before 0005; not measured again**

<!-- bare module -->
| Pages written | Which | Runs x rewinds | Pages put back | Pause | Release, and copy | Devices | CPU | Resume | **All five** | The call, as its caller sees it | p99 of the call | Rewinds a second, one after another |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 100 | stock | 5 x 2,000 | 167 | 19 | 469 | 264 | 22 | 138 | 911 (905 to 950) | 1,027 (1,025 to 1,067) | 1,297 (1,207 to 1,414) | 974 |
| 100 | batched | 5 x 2,000 | 166 | 19 | 293 | 268 | 22 | 139 | 761 (711 to 770) | 886 (827 to 899) | 1,083 (986 to 1,237) | 1,129 |
| 1,000 | stock | 5 x 1,000 | 1,068 | 20 | 2,618 | 281 | 23 | 143 | 3,105 (3,075 to 3,339) | 3,378 (3,274 to 3,578) | 4,025 (3,987 to 4,125) | 296 |
| 1,000 | batched | 5 x 1,000 | 1,069 | 20 | 899 | 286 | 23 | 146 | 1,388 (1,299 to 1,463) | 1,536 (1,465 to 1,622) | 2,068 (1,946 to 2,344) | 651 |
| 10,000 | stock | 5 x 100 | 10,101 | 28 | 24,450 | 549 | 31 | 177 | 25,208 (23,856 to 26,257) | 25,712 (24,201 to 26,546) | 27,042 (26,017 to 27,672) | 39 |
| 10,000 | batched | 5 x 100 | 10,101 | 25 | 6,537 | 527 | 32 | 177 | 7,302 (7,056 to 7,475) | 7,702 (7,311 to 7,829) | 8,287 (7,769 to 8,870) | 130 |

*bare, Amazon EC2 c6a.metal; AMD EPYC 7R13 48-Core Processor, 192 processors, 376GiB, kernel 7.0.0-1021-aws; 2026-12-28T22:49:23Z; `RUNS=5 ci/measure/module target/release/build/virtax-host-module/fb0e45cd4053b44a/out/module/virtax_host.ko`*
<!-- end -->

**Nested**

<!-- nested module -->
| Pages written | Which | Runs x rewinds | Pages put back | Pause | Release, and copy | Devices | CPU | Resume | **All five** | The call, as its caller sees it | p99 of the call | Rewinds a second, one after another |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 100 | stock | 5 x 2,000 | 177 | 36 | 600 | 473 | 26 | 122 | 1,282 (1,179 to 1,306) | 1,667 (1,551 to 1,688) | 3,009 (2,896 to 3,415) | 600 |
| 100 | batched | 5 x 2,000 | 176 | 38 | 405 | 465 | 26 | 123 | 1,062 (996 to 1,137) | 1,437 (1,342 to 1,500) | 2,594 (2,471 to 2,668) | 696 |
| 1,000 | stock | 5 x 1,000 | 1,077 | 53 | 2,803 | 720 | 35 | 147 | 3,776 (3,652 to 3,817) | 4,296 (4,178 to 4,370) | 8,517 (8,318 to 9,477) | 233 |
| 1,000 | batched | 5 x 1,000 | 1,078 | 52 | 1,189 | 690 | 35 | 148 | 2,172 (2,053 to 2,234) | 2,679 (2,545 to 2,697) | 4,657 (4,617 to 4,758) | 373 |
| 10,000 | stock | 5 x 100 | 10,151 | 62 | 22,880 | 800 | 41 | 153 | 23,858 (22,867 to 26,992) | 24,504 (23,537 to 27,678) | 55,653 (54,940 to 61,429) | 41 |
| 10,000 | batched | 5 x 100 | 10,117 | 60 | 7,475 | 784 | 37 | 150 | 8,504 (8,372 to 8,639) | 9,109 (8,948 to 9,278) | 19,929 (19,181 to 23,818) | 110 |

*nested; AMD EPYC, 16 processors, 31GiB, kernel 6.18.0-boxd6; 2026-12-28T03:39:05Z; `ci/measure/module target/release/build/virtax-host-module/fb0e45cd4053b44a/out/module/virtax_host.ko (RUNS=5)`*
<!-- end -->

## 9. Campaigns

Coverage steering on, copy-back, one rewind in 1,000 looked at by the oracle, run by `ci/measure/campaign`. Not a benchmark: on the nested host other work ran beside it, and on bare metal the two targets ran beside each other. An input over its time budget is cut off and kept to be looked at; since the second leg that is 1.5 s for Valkey, or its slowest inputs fill the time.

**Nested.** Machines side by side on 2026-12-28 (UTC): eight, four of each target, from 00:43 to 01:03 and from 01:12 to 01:22; seven, three of them Valkey, from 04:40 to 07:04; six until 07:44, as one module machine had ended on files that our own script took for seeds; seven from then to the end. The campaigns ended at 08:45:35, by our own order, each machine at the end of its leg.

<!-- nested campaigns -->
| Target | Machines, at most | Hours of machines | Executions | A second, each machine | Most edges in a leg | Crashes | Over the time budget | Rewinds looked at that were exact |
|---|---|---|---|---|---|---|---|---|
| module | 4 | 17.3 | 508,966 | 8.2 | 2,194 | 7 | 142 | 482 of 482 |
| valkey | 4 | 14.0 | 650,486 | 12.9 | 12,387 | 0 | 5,921 | 629 of 629 |
| **all** | 8 | 31.3 | 1,159,452 |  |  | 7 | 6,063 | 1,111 of 1,111 |

**Host:** nested; AMD EPYC, 16 vCPUs, 31GiB, kernel 6.18.0-boxd6.

**Crashes:** the campaigns found one crash, in our own test harness, since fixed; none in Virtax or Valkey. A leg counts a crash once, and seven legs had this one. That it is the same one is told by its key; the input of each leg was not run again, and only the smallest one was kept.

**Most edges, module:** the 45 legs that ended before 2026-12-28T07:44:23Z are left out of this one number, and of no other. 3 of them ended before their first input; the most that one of the others says is 65,536. Until then our own harness could write over its coverage map, which then counts as edges, 65,536 when all of it is full. Six legs are plainly wrong (2,601, 11,884, and four with a full map). But any leg on that harness could be, so all of them are left out. Once its map was full, a leg could see nothing new and went on without steering. It is fixed in dbc7ca0. The Valkey legs are not affected: their harness is another program, `harness/src/bin/valkey.rs`, without the code that did it, `harness/src/bin/module/world.rs`.

101 legs, that ended from 2026-12-28T01:03:04Z to 2026-12-28T08:45:35Z. The newest start of each target:

*nested; AMD EPYC, 16 processors, 31GiB, kernel 6.18.0-boxd6; 2026-12-28T07:44:23Z; `LEG=1200 ci/measure/campaign start ~/campaigns valkey 3 ~/bundle/targets/valkey /usr/share/virtax/guest/bzImage targets/valkey/seeds --copy-back --check 1000 --budget-ms 1500`*

*nested; AMD EPYC, 16 processors, 31GiB, kernel 6.18.0-boxd6; 2026-12-28T07:44:23Z; `LEG=1200 ci/measure/campaign start ~/campaigns module 4 ~/bundle/targets/module ~/bundle/targets/bzImage-module targets/module/seeds --copy-back --check 1000`*
<!-- end -->

**Bare metal, 2026-12-29, the second session: with the fixed baseline and patches 0005 to 0007.** 64 machines of each target side by side, one leg of 600 s each.

<!-- metal campaigns -->
| Target | Machines, at most | Hours of machines | Executions | A second, each machine | Most edges in a leg | Crashes | Over the time budget | Rewinds looked at that were exact |
|---|---|---|---|---|---|---|---|---|
| module | 64 | 10.7 | 1,350,468 | 35.1 | 2,160 | 0 | 47 | 1,317 of 1,317 |
| valkey | 64 | 10.7 | 2,236,570 | 58.2 | 11,318 | 0 | 0 | 2,206 of 2,206 |
| **all** | 128 | 21.3 | 3,587,038 |  |  | 0 | 47 | 3,523 of 3,523 |

**Host:** bare; AMD EPYC 7R13 48-Core Processor, 192 vCPUs, 376GiB, kernel 7.0.0-1021-aws.

128 legs, that ended from 2026-12-29T16:17:49Z to 2026-12-29T16:17:57Z. The newest start of each target:

*bare, Amazon EC2 c6a.metal; AMD EPYC 7R13 48-Core Processor, 192 processors, 376GiB, kernel 7.0.0-1021-aws; 2026-12-29T16:07:44Z; `LEG=600 ci/measure/campaign start ~/last/measure-campaign valkey 64 ~/last/measure-bundle/targets/valkey /usr/share/virtax/guest/bzImage targets/valkey/seeds --copy-back --check 1000 --budget-ms 1500`*

*bare, Amazon EC2 c6a.metal; AMD EPYC 7R13 48-Core Processor, 192 processors, 376GiB, kernel 7.0.0-1021-aws; 2026-12-29T16:07:44Z; `LEG=600 ci/measure/campaign start ~/last/measure-campaign module 64 ~/last/measure-bundle/targets/module ~/last/measure-bundle/targets/bzImage-module targets/module/seeds --copy-back --check 1000`*
<!-- end -->

No crash. The 47 inputs over the time budget, all of the module, were not looked at.

On the nested host the totals are of all legs, those of earlier starts too, on the same host: legs of 10 and of 20 minutes, and in the first start no time budget of its own for Valkey.

**Over the time budget on the nested host, looked at:** all 142 inputs of the module, each run again on another nested host with its own time limit of 20 s or more, on the harness of its leg, on the fixed one, or on both. 48 end, in 6 to 9 s against the budget of 5 s. The other 94 stand still because of how our own harness uses the module (56 and 38, by two causes): with that one cause taken away, each of the 94 ends. None is counted as a defect of Virtax. That was on 2026-12-29, from 01:45 to 05:40 UTC, with `targets/run DIRECTORY KERNEL --seeds INPUT --inputs 2 --patience 20` for each input, and 45 in place of 20 on some of the harnesses that looked for the cause. Of Valkey's 5,921, the 601 that were run again, with 20 s each, all end; the other 5,320 were not run again. Those were 300 on 2026-12-28 on the campaigns' own host and 301 on 2026-12-29 on the other, with `fuzz/bin/run rewind DIRECTORY KERNEL --seeds INPUTS --inputs COUNT --copy-back --check EVERY --budget-ms 20000`. The inputs and the logs of all this are not in this repository.

## 10. Earlier runs of the fuzzer

From logs of 2026-12-27, before the scripts here and before the final build: all nested, on the same host as the other nested tables, in release mode. Not run again since.

**Is a planted bug found from the seeds?** Campaigns with coverage steering, side by side, each until its first crash or its end (`fuzz/bin/many ... --until-crash`). The Valkey campaigns ran for up to 480 seconds, or 1,400 inputs.

<!-- earlier planted -->
| Planted in | Campaigns that found it | After, s | After, executions | Executions of all | Run on |
|---|---|---|---|---|---|
| module | **8 of 8** | 41 (26 to 66) | 573 (334 to 1,279) | 5,059 | 2026-12-27 |
| valkey | **1 of 26** | 178 | 1,325 | 39,275 | 2026-12-27 |
<!-- end -->

*nested, on the host of the other nested tables, 2026-12-27 UTC. Module: 8 machines side by side, 12:06 to 12:08, one rewind in 100 hashed. Valkey: 8 machines for 480 s, ended by 08:41, one in 1,000 hashed; then three rounds of 6 machines with 1,400 inputs each, 12:45 to 12:59, one in 100 hashed. `fuzz/bin/many MACHINES OUT DIRECTORY KERNEL ... --until-crash`; the rest of the command lines was not kept. Logs: `planted-*` in [`measurements/logs/2026-12-27-nested`](measurements/logs/2026-12-27-nested/)*

So each campaign on the module found its bug, and the one in Valkey cannot be counted on.

**Does it help to start from a state that a campaign found?** (`fuzz/points/scenario TARGET state`, Valkey with the planted bug.) A campaign of 60 s keeps the state after an input that opens many new edges. Then a campaign runs from that state for 120 s, and two from the base for 180 s, one of them with other random numbers, to see what chance alone is worth.

<!-- earlier states -->
| Round | New edges of the state's input | Edges from the state | from the base | from the base again | State, and not base | Base again, and not base (chance) | State, and in neither base |
|---|---|---|---|---|---|---|---|
| 1 | 139, at 58 s | 8,389 | 8,452 | 8,595 | 276 | 620 | 141 |
| 2 | 135, at 42 s | 8,684 | 8,400 | 8,793 | 514 | 910 | 234 |
| 3 | 55, at 57 s | 8,350 | 8,778 | 8,800 | 95 | 639 | 58 |
| 4 | 50, at 45 s | 8,787 | 8,606 | 8,665 | 503 | 672 | 235 |

The state led to more new edges than chance did in **0 of 4** rounds.

*nested; 2026-12-27*
<!-- end -->

*On the same host. `fuzz/points/scenario TARGET state`, called three times: for round 1, for rounds 2 and 3, and for round 4; what else was on those command lines was not kept, and the logs have no time of day. Each figure is one campaign, so there is no spread but that between the rounds. Logs: `states-*` in the same folder*

So this is no evidence that a state picked by the rule helps coverage on this target.

## 11. What is worse than hoped, and what is not here

- **Copy-back stops helping when a rewind has many pages.** It keeps 1,500 pages at most; at 10,000 it is no faster than release, and in the second session on bare metal its median was 6% higher (section 2).
- **The tail is long** on the nested host, where the 99th percentile of the call is about twice its median. On bare metal it is 1.1 to 1.4 times in the first session and 1.1 to 1.3 in the second (section 2).
- **A mark is slower on the bare-metal host** than on the nested one (section 2). Most of it is the freeze of the memory (section 2); why that takes longer there we do not know.
- **The machine's own run is most of an input** (section 3, where the time goes), and its mean is far above its median: a few inputs take most of the time. A faster rewind cannot help there, so a loop gains less than section 2 alone suggests.
- **Copy-back gains less when coverage steers** the Valkey campaign than on the fixed list of inputs, with one machine and, on bare metal, with four (section 3): the campaign finds inputs that write much and keeps them.
- **Four machines are not four times one** on the nested host; on bare metal they are 3.7 to 3.9 times one on Valkey (section 3).
- **`vx machine rewind` is mostly the command itself:** `vx machine get`, which does nothing to the machine, takes nearly as long (section 4).
- **Without the TLB flush a guest can run on with torn memory, on AMD too:** once in eight runs on bare metal, never in four on the nested AMD host (section 7), and more often on the Intel host (section 12).
- **Numbers of different days differ**, by more than a tenth for the same loop on the same nested host. Compare within a table, not between them.
- **Not run by `ci/measure`:** the suites for memory that was put away and for the patched host module; the module target's loop with coverage steering; Arm processors; guests with more than one processor. Intel was run on one nested host only, and on a second by CI ([section 12](#12-on-an-intel-host-nested)). The suite of marks at a random moment runs on 20 machines here, for the time.
- **Not run on bare metal at all:** the measured campaigns on the planted bugs and from saved states (section 10). Of `fuzz/points` two parts ran there, `crash`, which starts with the planted Valkey input among its seeds, and `fan`.
- **One check failed once on bare metal:** a case of `harness/amb`, by the test's own chance and not by a rewind ([section 13](#13-the-second-session-on-bare-metal-the-host-and-the-checks)).
- **Runs of the fuzz loop are short**, 30 to 300 seconds, for the time as well. Section 9 has long ones. On bare metal, stock Virtax with 8 machines at a time slows down within a run, so the ratio to it depends on the length (section 3).

## 12. On an Intel host, nested

One cloud machine, rented for this on 2026-12-29 UTC and ended since, whose own processors are virtual. KVM there delivered interrupts through APICv. The build has [`patches/0005`](patches/0005-intel-segments.patch), with which a mark has KVM write the special registers back once before it reads them. Nothing here is about speed, and "exact" is what it is in section 1. No Intel host was tried on bare metal.

**Without that patch** no rewind was exact: 0 of 50 in each mode, all told by the processor's hash alone. A build for tests that has the patch and leaves this one step out had 0 of 100, and the saved processor then differed from the mark's in four values: the "accessed" bit of DS, ES, FS and GS, which were unusable. These were one run each, of `rewind/run cycle --pages 100 --rewinds 50 --hash`, with the build from before the patch as `VMM` and with `COPY_BACK=1` for the second mode, and of `SKIP=segments rewind/run cycle --pages 100 --rewinds 100 --hash`; the four values were written out by one more change to the build for tests, which is not in this repository. Neither are the logs.

**With it:**

<!-- intel exact -->
| Suite | Release | Copy-back |
|---|---|---|
| controls | FAIL, not each told | FAIL, not each told |
| loop | PASS, 1,000 of 1,000 exact | PASS, 1,000 of 1,000 exact |
| working | PASS, 1,000 of 1,000 exact | PASS, 1,000 of 1,000 exact |
| marks at a random moment | PASS, 40 of 40 exact | PASS, 240 of 240 exact |
| devices | PASS, 20 of 20 exact | PASS, 20 of 20 exact |
| refusals | FAIL | FAIL |
| torn | PASS | PASS |
| after copy-back |  | PASS |

*nested, Amazon EC2 c8i.4xlarge; Intel(R) Xeon(R) 6975P-C, 16 processors, 31GiB, kernel 7.0.0-1021-aws; 2026-12-29T02:04:40Z; `RUNS=5 ci/measure/exact controls release copy-back`*
<!-- end -->

Both FAIL lines are explained, and neither is counted as a pass:

- **`controls`: 13 of the 14 were told in both modes,** each in the class of state that was left out. The one for the TLB was not. KVM on Intel also flushes when a machine's processor is loaded on another processor of the host, and counts that: without our flush it still counted one for each rewind. With all of it kept on one processor of the host the control was told, 5 times of 5 (below). It is now run like that everywhere ([`rewind/controls`](rewind/controls)), and so is a check that the flush is there. That change is from after the host was gone. The control in its new form was run on Intel since, by CI (at the end of this section); the check that the flush is there was run on AMD only.
- **`refusals`: 5 lines not as wanted, in both modes.** Three refusals could not be brought about: a guest ready to run machines of its own (EFER.SVME; two lines, at the mark and after it), a changed DE_CFG and recorded last branches. What the guest did for them did not take there, so there was nothing to refuse. The fifth line, a MISMATCH, follows from the first: the suite expects its second mark to be refused, here it was made, and it took the first one's place, so the machine was no longer put back to the first. Without that second mark the same line says exact, in both modes.

The fuzzer's own check, `fuzz/bin/check`, passed in both modes: 100 of 100 rewinds exact after crashes, hangs and panics, and each of its controls told, three with release and five with copy-back.

**A guest that breaks without the TLB flush.** The program of section 7, 1,000 rewinds in each row:

<!-- intel tlb -->
| Flush asked for | Runs on | Wait after the port, us | Rewinds done | KVM's flushes, second half | What the guest found |
|---|---|---|---|---|---|
| yes | any | 5000 | 1000 of 1000 | 1000 | no fault |
| no | any | 5000 | 1000 of 1000 | 500 | no fault |
| yes | one processor of the host | 5000 | 1000 of 1000 | 500 | no fault |
| no | one processor of the host | 5000 | 1000 of 1000 | 0 | no fault |
| yes | any | 100 | 1000 of 1000 | 1000 | no fault |
| no | any | 100 | 1000 of 1000 | 500 | no fault |
| yes | one processor of the host | 100 | 1000 of 1000 | 500 | no fault |
| no | one processor of the host | 100 | 222 of 1000 | - | the guest found its memory torn: byte 0x3 |

*nested, Amazon EC2 c8i.4xlarge; Intel(R) Xeon(R) 6975P-C, 16 processors, 31GiB, kernel 7.0.0-1021-aws; 2026-12-29T02:28:59Z; `RUNS=5 ci/measure/tlb 1000`*
<!-- end -->

The guest of the last row found something else than what it had written, and the flush is all that sets it apart from the row above it. So the two were run 5 times more in turn, with 2,000 rewinds each. **Without the flush the guest found its memory torn in 3 of 5 runs,** after 8, 272 and 1,193 rewinds; in the other two KVM's counter told, with 0 flushes in the last 1,000 rewinds. **With the flush no guest found a fault in 5 runs,** and KVM counted 1,000 flushes in the last 1,000 rewinds of each. The command, with the build for tests as `VMM` and `SKIP=` for the runs with the flush: `COPY_BACK=1 SKIP=tlb taskset -c 15 rewind/run cycle --pages 100 --rewinds 2000 --spin-us 100`; the logs of these ten runs are not in this repository. On AMD one guest found one, on bare metal and without the flush (section 7). Patches 0006 and 0007 are from after this host was gone; on Intel only CI ran them, as follows.

**On a second Intel host, by CI.** Run [52609031361](https://github.com/BashaarJavaid/rewind/actions/runs/52609031361) of CI, on 2026-12-29 at commit d6c731b, was on hosted runners of GitHub's, with 4 processors that are virtual too. GitHub picks the processor for each run. [Attempt 1](https://github.com/BashaarJavaid/rewind/actions/runs/52609031361/attempts/1) got an Intel Xeon 6975P-C, the same model as above, with Linux 7.0.0-1018-aws; [attempt 2](https://github.com/BashaarJavaid/rewind/actions/runs/52609031361/attempts/2) an AMD EPYC 9V74 with Linux 7.0.0-1020-azure. The VMM had all 13 patches, 0006 and 0007 among them, and the host module was the release's. On both, `rewind/check loop controls` in release mode and `rewind/check loop` with copy-back passed: 1,000 of 1,000 rewinds exact in each mode, and each of the 14 controls told. The one for the TLB, with the machine kept on one processor of the host, was told by 0 flushes in the last 100 rewinds. Not run there: the other suites, so none of what 0006 and 0007 refuse; `vx machine rewind`; the fuzz loop. No time is quoted from there. GitHub does not keep its logs for good, so the log of the job that did this in attempt 1 is in [`measurements/logs/2026-12-29-ci-intel/job.log`](measurements/logs/2026-12-29-ci-intel/job.log), as GitHub gave it: the processor is at its line 159 and the results are at lines 873 to 894. The logs of attempt 2 and of the other jobs are on GitHub only.

## 13. The second session on bare metal: the host, and the checks

On 2026-12-29, from 13:51:48 to 16:25:28 UTC, by `ci/measure/all` at commit bf0c25c, with a limit of 155 minutes. The gate before all else: 100 of 100 rewinds exact in each mode, and the installed Virtax the release's own by its sha256.

**Not run, for lack of time:** the batched release (section 8), the module target's loop and the steps of an input (section 3), the loop with coverage steering (section 3), and more pairs of the 300 s runs. Those tables are the first session's.

<!-- metal host -->
| What |  |
|---|---|
| load | 6.46 5.84 2.55 1/3373 47520 |
| volume | gp3,16000-IOPS,1000-MiB/s; nvme0n1 200G Amazon Elastic Block Store  |
| avic | N |
| npt | Y |
| vls | 1 |
| delivered | 0 interrupts by AVIC or APICv in 100 rewinds |

*bare, Amazon EC2 c6a.metal; AMD EPYC 7R13 48-Core Processor, 192 processors, 376GiB, kernel 7.0.0-1021-aws; 2026-12-29T13:57:37Z; `RUNS=5 ci/measure/gate`; measured at commit bf0c25c24fda*
<!-- end -->

The checks that parts of this repository have of their own. `fuzz/points` ran two of its parts, `crash` and `fan`, on the patched worker.

<!-- metal checks -->
| Check | Release | Copy-back |
|---|---|---|
| `fuzz/bin/check` | PASS, 5 of 5 | PASS, 7 of 7 |
| `harness/amb` | FAIL, 6 of 7 | PASS, 7 of 7 |
| `view/run` | PASS, 1 of 1 |  |
| `fuzz/points` | PASS, 1 of 1 |  |

*bare, Amazon EC2 c6a.metal; AMD EPYC 7R13 48-Core Processor, 192 processors, 376GiB, kernel 7.0.0-1021-aws; 2026-12-29T16:02:38Z; `RUNS=5 ci/measure/checks parts`; measured at commit bf0c25c24fda*

*bare, Amazon EC2 c6a.metal; AMD EPYC 7R13 48-Core Processor, 192 processors, 376GiB, kernel 7.0.0-1021-aws; 2026-12-29T16:05:18Z; `RUNS=5 SECONDS_EACH=30 ci/measure/checks points ~/last/measure-programs ~/last/measure-bundle/targets/valkey-planted`; measured at commit bf0c25c24fda*
<!-- end -->

**The one FAIL is `odd turncoat` of `harness/amb`, in release mode, one of its seven cases.** The same case passed with copy-back in the same step, and in both modes in two rehearsals of the session on a nested host. The case runs a guest that is to be caught: it draws at random, 1 in 8 at each of 40 places, whether it fails there, and the test wants the host to see it fail where it guessed before. Here it failed once, was put back (exact by the oracle), and then drew no failure at any of the 40 places, so it ran to its end and there was nothing to catch. So the check failed by the test's own chance, and not by a rewind; in the table it counts as failed. The evidence: on 2026-12-29 the case was run 300 times more, in release mode, on a nested AMD host with 8 processors, at the same commit, from 16:47 to 17:04 UTC, by `harness/amb/run solve "odd turncoat" --check 1`. 296 passed and 4 ended the same way, with no failure drawn after the last rewind; all 548 rewinds of the 300 runs were exact, and so was the last one that ends each run. The logs of these runs are not in this repository. By our count, a simulation of two million correct searches that is not in it either, 1.35% of them end so.
