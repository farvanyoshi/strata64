# Counted-loop exit lowering — compiler milestone v0.12

This compiler-only milestone removes repeated exit-PHI capture traffic measured
in v0.11. ISA encodings, machine profiles, instruction timing, RTL, native-call
ABI and register-allocation defaults do not change.

`--loop-exits staged|split` is supported by typed commands and the standalone
backend. Staged retains v0.11 counted-latch lowering. Split is the default after the staged/split differential, oracle, RTL and
full-suite gates.
It affects eligible counted loops in `counted` and `all` modes.

For a loop with exit PHIs, split reads LC and tests zero using reserved scratch
r28 and predicate pair p14/p15 at the latch, after source effects and restored
call state. When LC is nonzero, it captures/applies all header PHIs and executes
br.cloop. When LC is zero, it captures/applies all exit PHIs without first changing
header homes. LC remains zero. Parent counter restoration stays on the exit path.
Zero-trip guards, induction updates, observable memory order and checked frames
remain unchanged. Each selected edge retains capture-before-apply parallel PHI
semantics, including cycles and shared/reused register homes.

Loops without exit PHIs retain staged lowering: adding a counter test would add
control overhead with no per-iteration exit capture to remove. No profiling,
rotation, coalescing, speculative value reuse or new instruction is introduced.
Preparations still run after emission/allocation, and independent final-byte
verification with original-IR baseline fallback remains mandatory.

The gate compares staged/split across all three allocators, zero/one/many trips,
PHI cycles, pressure, nested loops, real/recursive/mutual calls and borrowed
objects. Compare exact model/RTL state, complete local memory and issue timing
for each variant. Require reduced traffic and cycles on designated PHI/pressure
fixtures, retain no-exit-PHI behavior, publish other regressions, run the existing
suite and default/option compatibility checks, then refresh the archive/checksums.

The baseline and prepared-only control-flow modes, and counted loops without
exit PHIs, retain identical executable bytes across strategies. Frame sizes do
not grow. See reports/loop-exits-summary.md for measured results and remaining
regressions. Existing v0.11 executables remain compatible because ISA/profile
fingerprints have not changed. Library TypedOptions includes a loop_exits field.
