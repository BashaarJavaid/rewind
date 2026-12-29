# The logs of the nested AMD host

What the scripts of `ci/measure` printed on 2026-12-28 (UTC) on a cloud machine whose own processors are virtual: AMD EPYC, 16 processors, 31 GiB, Linux 6.18.0-boxd6. It was before patches 0005, 0006 and 0007 and with the first baseline; the commit was not written down. Every table of [`MEASUREMENTS.md`](../../../MEASUREMENTS.md) between `<!-- nested ... -->` and `<!-- end -->` is worked out from these files:

```
ci/measure/report MEASUREMENTS.md nested=measurements/logs/2026-12-28-nested
git diff --exit-code MEASUREMENTS.md    # no change
```

| Files | What |
|---|---|
| `*.log`, `programs.out` | what each step printed: its command, date and host, each run, and lines that begin with `@`, which the report reads |
| `exact/` | each suite's own output, in both modes |
| `rewind.before-1798423469` | a first start of that step, which was cut off; in no table |
| `progress`, `on-host.out` | when each step began and ended; the second has the last start only |
| `campaign.tsv`, `campaign.log` | one line for each leg of the campaigns, and the start of the newest ones |
| `campaign.crashes`, `campaign.edges` | written by hand: what the crashes are, and which legs say nothing true about edges |

**Not in this folder:** `host.log`, facts of the host, with its name; `held`, `began` and `finished`, the script's notes to itself; `virtax.log`, `tools.log` and `disk.log`, which are empty; and the inputs that the campaigns saved. No table is worked out from any of them. Nothing was edited for publishing.
