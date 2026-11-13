# V1 functional interpreter

The first functional interpreter increment consumes installed STRATA04 images.
The evaluator decodes bundle words and computes values and effects independently
of the verifier, the legacy interpreter and the future cycle/event engine.

```sh
cargo run --offline -- interpret-v1 program.elf --max-cycles 100000
cargo test --offline --test v1_functional
cargo test --offline --lib v1::functional::
```

The CLI accepts a shared-image ELF for the reference profile. It verifies final
bytes, installs them and runs to halt, an architectural fault or the cycle
budget. Use `v1::functional::Functional` through `Installer` for joint verified
deployments, snapshots, streamed traces and external event replay. The CLI
supplies no external responses. Replay callers construct a versioned
`Scenario`, call `Replay::start`, then call `Functional::replay_step` at each
boundary. Scalar global success events carry an empty payload because the
interpreter reads memory and computes the result at linearization. Scalar
global errors can report a zero-byte prefix. Mode T waits keep their original
deadline and retain the tag on failure. Checkpoint restoration requires a
fresh isolated interpreter with the same installed identity.

## Implemented subset

- Physical scalar, vector, predicate and branch banks and LC/EC/RRB. Operands
  come from the pre-issue state. Delayed writes bind physical destinations at
  issue. A fault cancels the whole bundle and prior fixed results drain.
- Scalar integer, predicate and parsing instructions, typed vector arithmetic,
  conversions and reductions, AES and SHA rounds, byte and CRC operations, and
  floating-point arithmetic including fused operations and all three
  approximations. The float evaluator uses exact integer significands.
  Reciprocal and reciprocal square root compare exact dyadic midpoints.
  Exponential evaluation refines integer intervals until both bounds round
  to the same binary32 result, before applying the specified precision reduction.
- Direct/prepared/native control transfers, counted/rotating loops, tagged
  instruction buffers, the supported control-register subset, and reference
  fixed-interleave and switch-on-wait issue selection. Native return membership
  uses the installed bitmap. The loader conservatively retains unknown
  continuations after a native call, even if execution later halts.
- Local scalar/vector memory, gather, ACT, byte-level speculative store
  forwarding and fixed 16-cycle commit. Scalar DRAM/shared async loads,
  stores, atomics and fences use explicit ordered responses and Mode F/T waits.
  Local and sparse fabric memory use zero as the initial value of unseeded
  bytes in this backend. Programs should initialize data they read.

Installation rejects unsupported instructions and handler or interrupt-enabled
deployments before replacing the old state. DMA, instruction staging, cache and mailboxes are pending. A remote-local
fabric access stops with an unsupported-execution host diagnostic. Faults currently stop
at the drained host boundary. Separate handler banks, interrupt delivery,
repair and checked resume are pending. Full interpreter conformance is a
separate gate before starting the independent cycle/event engine.

The acceptance cases compare concrete values and cycles for rotating physical
destinations, wrapped predicate reductions, cold and prepared transfers,
fault cancellation, commit drain, and simultaneous wait publication and issue.
Numerical tests include literal expected bits and independent seeded binary32
and binary64 arithmetic comparisons. The replay fixture restores a checkpoint
with a pending wait and compares the remaining trace and full snapshot.
