# V1 cycle/event simulator

The independent cycle engine executes installed STRATA04 images through
`v1::cycle::CycleSimulator`. Create it with `Installer`, activate a
`VerifiedDeployment` and call `step`, `run` or `replay_step`. Snapshots and
traces use the existing V1 interfaces. Checkpoints contain the engine's own
fetch latches, calendars, banks, and fabric and restore into a fresh isolated
installation of the same deployment.

The engine fetches encoded words from a banked instruction store. A bundle
samples its physical operands before staging writes, control effects, stores
and requests. Accepted fixed effects enter per-core due-cycle calendars.
Preparation has a generation-checked response event and a separate transfer
handoff. Tagged loop-buffer hits bypass the normal fetch read. The scheduler
uses core-cycle phases for fixed interleave and an owner/cursor for
switch-on-wait. It stages both cores' issue inputs before applying either
core's effects.

Each boundary applies fixed publication, explicit external inputs, wait
latching, interrupt recognition, uninterrupted wait publication, and issue
in E-002 order. The external transaction validates the entire event batch
before publishing it. DMA uses captured geometry and per-core service capacity.
Cache lookups reserve one set and their scheduled destinations even on a miss.
Remote-local leases and mailbox receipt identities bind the actual physical
object across cores.

Scalar, vector, FP, conversion, crypto and parsing units are independent of
the functional interpreter. The fused FP datapath accumulates integer
significands at a fixed binary point and rounds only at destination packing.
Reciprocal and reciprocal square root validate a numerical candidate against
exact dyadic boundaries. The exponential starts with a Q62 interval. When
the endpoints round differently, it forms the exact dyadic fractional
exponent and refines outward with repeated integer square roots and products.
The integer-exponent path includes the round-to-even tie at −150. Each
approximation rounds to binary32 before applying the 13-bit reduction.

Trap entry preserves the original bank and clock state, drains prior fixed
effects and dispatches verified handler PCs through a separate bank. Accepted
loads allocate nominal identities bound to physical registers. The issue
packet carries those identities through scalar and vector writes, predicate
logic, branch registers, counters, request operands and the bytes forwarded
from each buffered store. It retires identities when their last reference
disappears. A cache miss holds the destination reservation while preserving
its value, poison, and ACT entry.

Return capture projects these live facts, cache ways and reservations, exact
request generations and progress, ownership receipts, and a peer's in-flight
return fetch. It matches a checked whole-deployment alternative under the
current installed epoch. Host repair is validated before any changes are
applied. The recovery fixtures cover a dirty and pinned cache during peer
publication, original timed DMA deadlines, acquired ownership under both
schedulers, and discard of a failed fill after a partial dirty writeback.

The Phase 3 gate still requires full timing and numerical evidence and
additional recovery interactions. The standalone `simulate-v1` command
follows that gate.

## Run the evidence

```sh
cargo test --offline --test v1_cycle
cargo test --offline --test v1_functional cycle_engine_
cargo test --offline --lib cycle_increment_runs_installed -- --nocapture
cargo test --offline --lib independently_expected_register_effects -- --nocapture
python3 scripts/check.py --resume
```

The inventory compares installed traces with the functional engine across
all 163 opcodes and 535 encoded cases. Dedicated tests check literal
numerical results, LEQ visibility, rotating writebacks, preparation ages,
DMA progress, trap drain and retry, all eight reference contexts, and
activation of consumed staged code. The independent register audit also
executes 479 timing fixtures, checking each expected physical destination
and its exact writeback boundary.

`scripts/v1_approximation_oracle.py` runs a contiguous binary32 input shard
against a Linux MPFR library. It records the library and expected-value
hashes and tests both rounding steps. For example, use
`--mpfr /path/to/libmpfr.so.6 --first 0x3f7fe000 --count 16384`.
The exp2 oracle uses exact range implications for inputs at or above 128
and at or below −150. Coverage of the sampled shards is recorded separately
from the full binary32 domain.

The [joint recovery checkpoint](../reports/v1-cycle-recovery-checkpoint.json)
records the source-, tool- and artifact-bound regression run. The
[earlier checkpoint](../reports/v1-cycle-increment-checkpoint.json)
preserves the initial cycle-engine baseline.
