# V1 cycle/event simulator

The independent cycle engine executes installed STRATA04 images through
`strata simulate-v1 <image.elf> [--max-cycles N]` or
`v1::cycle::CycleSimulator`. The command verifies and installs a shared image
under the reference profile and defaults to 100,000 core cycles. A halt
prints each context's issue count and r8, followed by total core cycles.
Architectural faults and exhausted host budgets have distinct diagnostics.
Use Rust for explicit external events, checkpoints and joint per-core files.

In Rust, create the simulator with `Installer`, activate a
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
publication, original timed DMA deadlines, and discard of a failed fill
after a partial dirty writeback. In both schedulers, an interrupt on the
release-bearing delivery leaves the FIFO head and producer generation intact
until the original wait publishes exactly once after return. The producer
retains a checked speculative load and a configured cache in the same
deployment. The fixture uses a four-million-expansion verifier budget. Additional probes
cover saved branch and nop delays, ACT eviction with live results, and a
denied DMA receiver's zero-progress failure. The denial test injects that
state inside the simulator to exercise its defensive path.

## Run the evidence

```sh
cargo test --offline --test v1_cycle
cargo test --offline --test v1_functional cycle_engine_
cargo test --offline --lib cycle_increment_runs_installed -- --nocapture
cargo test --offline --lib independently_expected_register_effects -- --nocapture
python3 scripts/v1_approximation_oracle.py --mpfr /path/to/libmpfr.so.6 \
  --sweep --report build/v1-cycle-numerical-sweep-report.json
python3 scripts/v1_approximation_oracle.py --mpfr /path/to/libmpfr.so.6 \
  --engine functional --sweep --report build/v1-functional-numerical-sweep-report.json
python3 scripts/check.py --resume
```

The inventory compares installed traces with the functional engine across
all 163 opcodes and 535 encoded cases. Dedicated tests check literal
numerical results, LEQ visibility, rotating writebacks, preparation ages,
DMA progress, trap drain and retry, all eight reference contexts, and
activation of consumed staged code. The independent register audit also
executes 479 timing fixtures, checking each expected physical destination
and its exact writeback boundary. The encoded inventory separately checks
28 memory and control writeback cases. Boundary fixtures exercise the
five-result vector port limit, a prepared target crossing instruction SRAM
banks, and another context issuing after a dedicated wait publication.

The [cycle sweep](../reports/v1-cycle-numerical-sweep-report.json) and
[functional sweep](../reports/v1-functional-numerical-sweep-report.json)
each checked 4,833,279,996 binary32 input and operation pairs through both
rounding steps. Each enumerates positive finite inputs for reciprocal and reciprocal
square root. Reciprocal restores the input sign after positive-magnitude
rounding, and precision reduction preserves that sign. Negative finite
inputs to reciprocal square root yield canonical NaN. Signed zero,
infinity and NaN are handled by the special-value branches.

For exp2 the sweep enumerates both signs with magnitude above 2⁻²⁶
between −150 and 128. Convexity bounds \(2^a\) by \(1+a\) for
\(0\le a\le1\), so \(1-a\le2^{-a}\le1\). These bounds lie
inside the rounding interval of one for \(a\le2^{-26}\).
Values at or above 128 overflow, and values at or below −150
round to zero, including the tie at −150. Tests exercise these boundaries.

The oracle uses binary64 intervals and a table of 256 values generated
from directed MPFR evaluations. After subtracting the binary grid point
\(q/256\), the polynomial's argument is below \(1/256\).
The degree-five tail is smaller than 2⁻⁵⁵. Each Horner error from rounding
is attenuated by a factor below \(1/256\) at the next step. The resulting
coefficient, arithmetic and table errors fit inside the 2⁻⁴⁵ radius.
The reciprocal and root intervals use the same conservative relative
radius around at most two binary64 operations. If the interval
endpoints round differently, the oracle uses directed MPFR at the
individual input. That path resolved 11,266 cases.

The [Phase 3 checkpoint](../reports/v1-cycle-gate-checkpoint.json) binds the
regression suite and numerical report. The historical
[recovery checkpoint](../reports/v1-cycle-recovery-checkpoint.json) records
the previous increment. Phase 4 covers the full reference conformance matrix,
including workloads, capacity interactions and replay.
