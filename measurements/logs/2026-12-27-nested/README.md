# The logs of the earlier fuzzer runs, nested

From 2026-12-27, before the scripts in `ci/measure` and before the final build, on the same nested cloud machine as [`2026-12-28-nested`](../2026-12-28-nested/) (AMD, 16 virtual processors). Every table of [`MEASUREMENTS.md`](../../../MEASUREMENTS.md) between `<!-- earlier ... -->` and `<!-- end -->`, in section 10, is worked out from these files:

```
ci/measure/report MEASUREMENTS.md earlier=measurements/logs/2026-12-27-nested
git diff --exit-code MEASUREMENTS.md    # no change
```

| Files | What |
|---|---|
| `planted-module.*`, `planted-valkey-1.*`, `planted-valkey-2.*` | campaigns that look for a planted bug. `planted-valkey-1` begins with an earlier round on the module |
| `states-1.*` to `states-3.*` | campaigns from a saved state, and from the base |

**Every crash in these files is of a bug that we planted:** in Virtax's host module with [`targets/module/planted.patch`](../../../targets/module/planted.patch), in Valkey with [`targets/valkey/planted.patch`](../../../targets/valkey/planted.patch). None is a fault of Virtax or of Valkey.

Nothing was left out, and nothing was edited for publishing.
