# The logs of the second bare-metal session

What `ci/measure/all` printed on 2026-12-29, from 13:51:48 to 16:25:28 UTC, on an Amazon EC2 c6a.metal (AMD EPYC 7R13, 192 processors, 376 GiB, Linux 7.0.0-1021-aws), at commit bf0c25c. Every table of [`MEASUREMENTS.md`](../../../MEASUREMENTS.md) between `<!-- metal ... -->` and `<!-- end -->` is worked out from these files. To do that again, from the root of the repository:

```
ci/measure/report MEASUREMENTS.md metal=measurements/logs/2026-12-29-bare-metal
git diff --exit-code MEASUREMENTS.md    # no change
```

The logs behind the tables of the other hosts, and of the first session, are in the folders beside this one; that command leaves those tables as they are.

| Files | What |
|---|---|
| `*.log`, `programs.out` | what each step printed: its command, date and host, each run, and lines that begin with `@`, which the report reads |
| `progress`, `on-host.out` | when each step began and ended (the same text twice) |
| `commit` | the commit that was measured |
| `campaign.tsv` | one line for each leg of the campaigns |
| `exact/` | each suite's own output, in both modes; `checks/`: that of the checks |
| `fair-runs/`, `worker-runs/`, `pair-runs/`, `series-runs/` | for each run of the fuzz loop: `.log`, its output; `.each`, that of each rewound machine; `.phases`, where one machine ran, the times of the steps of an input; `.disk-before` and `.disk-after`, `/proc/diskstats` and the counters of the EBS volume (`ebs:`, log page 0xD0 in base64) |

**Not in this folder:**

- `*.journal.gz`: the worker's journal of each run, 65 files and 27 MB. No table is worked out from them.
- `campaign/`: the 47 inputs over the time budget that the campaigns saved. How many each leg had is in `campaign.tsv`.
- `virtax.log`, `tools.log` and `host.log`: the output of the installs, and facts of the host. No table is worked out from them.
- `held`, `began` and `finished`: the script's notes to itself.

Nothing was edited by hand. On the host, [`ci/measure/on-host`](../../../ci/measure/on-host) puts a word in brackets for each address, for the host's name and for the cluster's key, when a step is done; no file here had one.
