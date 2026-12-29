# The logs of up to 64 machines at once, first bare-metal session

From 2026-12-28 23:23 to 2026-12-29 00:17 UTC, on the same Amazon EC2 c6a.metal as [`2026-12-28-bare-metal`](../2026-12-28-bare-metal/), after it, and with the same build and the same baseline, which had a fault: [the second session](../2026-12-29-bare-metal/) replaces the ratios to stock. The table of [`MEASUREMENTS.md`](../../../MEASUREMENTS.md) between `<!-- whole loop -->` and `<!-- end -->`, in section 3, is worked out from `baseline.log`:

```
ci/measure/report MEASUREMENTS.md whole=measurements/logs/2026-12-28-bare-metal-whole-host
git diff --exit-code MEASUREMENTS.md    # no change
```

| Files | What |
|---|---|
| `baseline.log`, `progress` | five rounds of stock and of 1, 4 and 64 rewound machines, and when each round ended |
| `fresh.log`, `fresh.txt` | stock alone, with the control node and the worker started anew before each run, and a line for each of these runs: the 22.0 and 21.3 inputs a second that the text of section 3 has. In no table |

Nothing was left out, and nothing was edited for publishing.
