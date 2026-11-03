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
The production invariant map now holds one [revision 2 unified deployment
state](v1-state-model.md), including separate handler/suspended banks, immutable
original waits, explicit remaining delays, nominal allocation lifecycle/progress,
scheduler state and ownership intentions. Every entry is derived through the same
instruction/boundary driver. Read-only entry views cannot supply new assumptions.

Inference proposes entry invariants with deterministic widening. A separate
traversal checks reset inclusion, every instruction transfer, successor coverage
and preservation on every edge/backedge. The subset checker is separate from
inference's join/widening implementation. Supplied range/disjoint/loop/speculation
claims do not initialize facts or skip checks. Claims with no checked location
are rejected, including otherwise unnecessary claims.

The default effort budget is 1,000,000 state/edge expansions, including invariant
checking and annotation work. A separate 4,096-partition per-context bound, 256 guarded alternatives per
bundle, 64 speculative origins per value/state and 4,096 total dependency atoms
limit growth. Retained-state accounting is capped at 512 MiB and transition scratch at 32 MiB by default; both limits are explicit in `VerificationOptions`. Exhaustion and unsupported proofs reject. Small counted counters use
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
16-entry store epochs and fixed 16-cycle commit publication. A fence observes completion of prior
requests but neither consumes tags nor releases leases/publishes data.
Two new requests in one bundle must also have compatible leases.

Speculative provenance survives arithmetic, copies, predicates, predicated
assignments and branch/counter aliases. Before observable/dependent effects,
the builtin checker requires a matching poison/alias check and a checked upper
bounds condition for the captured address. Checks do not fabricate bounds or
alias facts. The current bounds recognizer is deliberately limited to supported
unsigned address comparisons with enough room for the complete byte footprint.
Recovery paths are analyzed. ACT eviction drops validation and never stalls.

The unified deployment relation carries actual fixed-interleave phase and
switch-on-wait owner, idle opportunities, blocking and wakeups, outstanding
writebacks and DMA/commit service calendars. It explores eligible response orders
and models the dedicated wait-result path independently from normal writebacks.
The existing universal writeback/lease envelopes remain an additional conservative
policy check: they can still reject safe schedules or handoffs. Completing the
whole-core/cross-core proof area is separate Step 3 work.

F waits retain possible pending/completed/error outcomes. T waits preserve original
budget identity, hide early responses and latch deadline success before interrupts.
Large timing values widen without absolute-cycle enumeration. Suspended request,
preparation and deadline facts advance during modeled handler cycles; saved nop/
branch delay remains frozen. No host-servicing time transition exists.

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

- Handler/interrupt authorization and repaired-state contracts, canonical resume
  digests, and runtime `validate_resume`. Their state/lifecycle prerequisites are
  represented and exercised through the unified driver.
- Remote-local grants/mailbox ownership handoff proofs and instruction-staging
  ownership; unsupported cases currently reject explicitly.
- Broader symbolic variable-size DMA/address/loop proofs and whole-deployment proof
  policies where the retained universal envelopes cannot establish safety.
- Immutable `VerifiedImage` approval bound to the complete checked inputs, with
  no conversion from the partial evidence types; multi-image combined analysis.
- Broader transition-oracle and all-family/system positive evidence,
  followed by the complete acceptance suite and refreshed reports/archive.

These are implementation limits, not alterations to the architectural contract.
A passing checked report is not a substitute for the unfinished approval gate.

The [Step 2 state-model replacement](v1-step2-progress.md) is scoped separately
from these completion gates. Neither a modeled retry nor an external ownership
intention grants permission to resume or transfer ownership.
