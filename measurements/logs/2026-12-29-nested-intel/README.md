# The logs of the nested Intel host

What two scripts of `ci/measure` printed on 2026-12-29 (UTC) on an Amazon EC2 c8i.4xlarge (Intel Xeon 6975P-C, 16 virtual processors, 31 GiB, Linux 7.0.0-1021-aws), with patch 0005; the commit was not written down. They are about exactness, not speed. Every table of [`MEASUREMENTS.md`](../../../MEASUREMENTS.md) between `<!-- intel ... -->` and `<!-- end -->`, in section 12, is worked out from these files:

```
ci/measure/report MEASUREMENTS.md intel=measurements/logs/2026-12-29-nested-intel
git diff --exit-code MEASUREMENTS.md    # no change
```

| Files | What |
|---|---|
| `exact.log`, `tlb.log` | what `ci/measure/exact` and `ci/measure/tlb` printed; the report reads the lines that begin with `@` |
| `exact-each/` | each suite's own output, in both modes |

The lines that say `WRONG`, `NOT TOLD` and `FAIL` are explained in section 12.

**Not in this folder:** the rest of the work on that host, among it the runs without patch 0005 that section 12 tells of: hundreds of megabytes of disks, kernels and traces. No table is worked out from it. Nothing was edited for publishing.
