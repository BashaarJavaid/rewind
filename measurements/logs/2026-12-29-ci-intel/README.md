# The log of the CI job on an Intel runner

What GitHub kept of one job of this repository's CI: `real Virtax v0.1.21 on our VMM build`, in [attempt 1 of run 52609031361](https://github.com/BashaarJavaid/rewind/actions/runs/52609031361/attempts/1), on 2026-12-29 from 20:38 to 21:03 UTC, at commit d6c731b. The runner was one of GitHub's own, whose processors are virtual. GitHub does not keep its logs for good, so this one is here.

| File | What |
|---|---|
| `job.log` | the job's log, 910 lines. Each has the step's name, a tab, the time and what was printed |

It is, byte for byte, what this gives, which keeps the lines of that one job and takes the first column, the job's name, away:

```
gh run view 52609031361 --repo BashaarJavaid/rewind --attempt 1 --log | grep '^real Virtax' | cut -f2-
```

No table of [`MEASUREMENTS.md`](../../../MEASUREMENTS.md) is worked out from it, and `ci/measure/report` does not read it. The paragraph "On a second Intel host, by CI" in section 12 tells of it:

| Lines | What |
|---|---|
| 155 to 159 | the runner: Ubuntu 24.04.5, Linux 7.0.0-1018-aws, nested, and at 159 the processor, `4 x Intel(R) Xeon(R) 6975P-C` |
| 873 and 874 | release mode, `loop`: 1,000 of 1,000 exact |
| 875 to 890 | release mode, `controls`: what each of the 14 broken rewinds was told by, and `every control was told` |
| 891 to 894 | with copy-back, `loop`: 1,107 pages kept, 1,000 flushes in the last 500 rewinds, 1,000 of 1,000 exact |

**Not in this folder:** the logs of the run's other three jobs, which build and test without a machine, and of attempt 2, which ran on an AMD EPYC 9V74. But for that cut nothing was edited for publishing.
