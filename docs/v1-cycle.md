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
exact dyadic boundaries. The exponential uses outward integer intervals.
An unresolved rounding interval returns a host numeric-budget stop.

Trap entry preserves the original bank and clock state, drains prior fixed
effects and dispatches verified handler PCs through a separate bank. The
checked resume adapter supports scalar recovery and ordinary asynchronous
requests, including a DMA response latched at the original timed deadline
and retained terminal mailbox delivery. It rejects a capture when exact
speculative, configured-cache or ownership-handoff provenance is unavailable.
These combined recovery paths and exhaustive timing/approximation evidence
remain part of the Phase 3 gate. The standalone `simulate-v1` command is
scheduled for that gate.

## Run the evidence

```sh
cargo test --offline --test v1_cycle
cargo test --offline --test v1_functional cycle_engine_
cargo test --offline --lib cycle_increment_runs_installed -- --nocapture
python3 scripts/check.py --resume
```

The inventory compares installed traces with the functional engine across
all 163 opcodes and 535 encoded cases. Dedicated tests check literal
numerical results, LEQ visibility, rotating writebacks, preparation ages,
DMA progress, trap drain and retry, all eight reference contexts, and
activation of consumed staged code. The
[cycle increment checkpoint](../reports/v1-cycle-increment-checkpoint.json)
records the source-, tool- and artifact-bound regression run.
