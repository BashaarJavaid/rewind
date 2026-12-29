# The logs of the first bare-metal session

What the scripts of `ci/measure` printed on 2026-12-28, from 21:10:40 to 23:18:08 UTC, on an Amazon EC2 c6a.metal (AMD EPYC 7R13, 192 processors, 376 GiB, Linux 7.0.0-1021-aws). It was before patches 0005, 0006 and 0007 and with a baseline that had a fault, so its ratios to stock are replaced by those of [the second session](../2026-12-29-bare-metal/); the commit was not written down. Every table of [`MEASUREMENTS.md`](../../../MEASUREMENTS.md) between `<!-- bare ... -->` and `<!-- end -->` is worked out from these files:

```
ci/measure/report MEASUREMENTS.md bare=measurements/logs/2026-12-28-bare-metal
git diff --exit-code MEASUREMENTS.md    # no change
```

What ran after these on the same host is in [`2026-12-28-bare-metal-whole-host`](../2026-12-28-bare-metal-whole-host/).

| Files | What |
|---|---|
| `*.log`, `programs.out` | what each step printed: its command, date and host, each run, and lines that begin with `@`, which the report reads |
| `exact/` | each suite's own output, in both modes |
| `progress`, `on-host.out` | when each step began and ended; the second has the last start only |

**Not in this folder:** `virtax.log`, `tools.log` and `host.log`, the output of the installs and facts of the host, with its addresses and name; `gate/`, the short check before the session; and `held`, `began` and `finished`, the script's notes to itself. No table is worked out from any of them. Nothing was edited for publishing.
