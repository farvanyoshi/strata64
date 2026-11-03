# V1 verifier implementation and completion gate

The V1 verifier is being implemented separately from the legacy scalar verifier.
`v1::verify::analyze_v1` currently returns **checked analysis evidence**, not
execution approval. `InspectedImage`, `TimingAnalysis`, `CheckedReport` and parsed
annotations cannot be converted into a runnable image. The full-verifier and
Phase 1 completion flags remain false. Neither execution engine has been expanded.

The optional solver roadmap was committed before implementation; see
[external-proof-solver.md](external-proof-solver.md). Only the builtin domain is
available. Selecting external assistance is an error, never an implicit fallback.
There is no placeholder Cargo feature.

## Common analysis

Analysis starts from declared reset/bootstrap context entries (supervisor, with
zeroed data/control registers and the configured deployment MODE), decodes final relocated regions,
and uses physical destinations bound at issue. Facts include unsigned intervals
and anchored congruences, safely restricted signed interpretations, affine
same-origin offsets, poison and speculative dependencies, actual predicate
exclusion, finite preparation provenance/age, LC/EC/RRB, pending writebacks,
requests and leases, cache summaries, ACT order and store/commit state.

Inference proposes entry invariants with deterministic widening. A separate
traversal checks reset inclusion, every instruction transfer, successor coverage
and preservation on every edge/backedge. The subset checker is separate from
inference's join/widening implementation. Supplied range/disjoint/loop/speculation
claims do not initialize facts or skip checks. Claims with no checked location
are rejected, including otherwise unnecessary claims.

The default effort budget is 1,000,000 state/edge expansions, including invariant
checking and annotation work. A separate 4,096-partition per-context bound, 256 guarded alternatives per
bundle, 64 speculative origins per value/state and 4,096 total dependency atoms
limit memory. Exhaustion and unsupported proofs reject. Small counted counters use
finite partitions; larger counters widen. This is not a termination prover.

Ordinary dynamic address/alignment/poison/overlap faults remain legal. Analysis
records required issue-time checks instead of promising general memory safety.
Unknown addresses still have to satisfy mandatory ownership/lease/cache proofs;
a dynamic Data check cannot replace those proofs. Speculative access faults
retain the suppressed-poison/recovery paths instead of terminating analysis.

## Resource and speculation increment

Implemented checks cover local scalar/vector/gather footprint envelopes, same-
bundle memory checks, local ownership, tag allocation/consumption, fixed-size DMA
including signed 2D strides and list/payload leases, zero sizes, cache geometry,
per-set reservations, pin/dirty restrictions, fills/flushes, ACT invalidation,
16-entry store epochs and fixed 16-cycle commit publication. A fence marks prior
requests complete but neither consumes tags nor releases leases/publishes data.
Two new requests in one bundle must also have compatible leases.

Speculative provenance survives arithmetic, copies, predicates, predicated
assignments and branch/counter aliases. Before observable/dependent effects,
the builtin checker requires a matching poison/alias check and a checked upper
bounds condition for the captured address. Checks do not fabricate bounds or
alias facts. The current bounds recognizer is deliberately limited to supported
unsigned address comparisons with enough room for the complete byte footprint.
Recovery paths are analyzed. ACT eviction drops validation and never stalls.

Whole-deployment checking combines universal per-context writeback envelopes,
retaining each fixed-interleave context's core-cycle phase, and checks local
lease/access envelopes between contexts and cores. Switch-on-wait currently uses
a stronger universal overlap envelope rather than an exact owner automaton.
Consequently some safe owner schedules are rejected. F waits include every delay
inside the fixed pipeline horizon and one saturated case; large T waits age to
saturation without enumerating every cycle. Dedicated wait-result paths remain
separate from fixed writeback ports. DMA and per-context commit service capacities
are separate, as required by the validated reference profile.

## CLI and independent challenges

`verify-v1 image.elf --proof-solver builtin --max-expansions 1000000` runs the
implemented checked analysis, but returns a nonzero closed-gate diagnostic even
when that partial analysis passes. It cannot produce approval yet. External
selection fails before image access with an unavailable-backend diagnostic.
`inspect-v1` remains structural and legacy `verify` retains its old behavior.

The test-only concrete oracle shares the closed decoder, but not effects tables,
latencies, transfer functions, facts or joins. Seeded reduced integer/DMA programs
are challenged at nine external delays, with separate encoded-operand mutations
and small reproducible early-read/lease counterexamples. This is a reduced test
oracle, not another full V1 execution engine. Checker tests corrupt initialization,
successor coverage, transfer facts and circular loop invariants independently of
worklist inference. Payload/partition/guard bounds reject excessive growth.

## Still required for the full-verifier gate

- Full handler/interrupt and repaired-state contracts, suspended waits and window
  repairs, canonical resume digests, and runtime `validate_resume`.
- Remote-local grants/mailbox ownership handoff proofs and instruction-staging
  ownership; unsupported cases currently reject explicitly.
- Broader symbolic variable-size DMA/address/loop proofs and precise switch owner
  analysis where universal envelopes cannot establish safety.
- Immutable `VerifiedImage` approval bound to the complete checked inputs, with
  no conversion from the partial evidence types; multi-image combined analysis.
- Broader transition-oracle and all-family/system positive evidence,
  followed by the complete acceptance suite and refreshed reports/archive.

These are implementation limits, not alterations to the architectural contract.
A passing checked report is not a substitute for the unfinished approval gate.

The subsequent [Step 2 entry/state increment](v1-step2-progress.md) adds common
entry derivation, separated suspended/handler banks and original wait timing
facts. Integration into every checked entry kind is still unfinished; Step 2
and the full-verifier gate remain open.
