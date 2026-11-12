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
The production invariant map now holds one [revision 10 unified deployment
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
Only the private checker module can construct checked invariant evidence. It
validates raw structure before interpretation, uses typed partition keys and
checker-owned component comparisons with explicit identity maps, and rejects
disconnected entry islands. Neither inference's normalization nor its predecessor
map supplies proof. The decoded instruction/boundary relation remains shared
trusted code, challenged by independent reduced oracles.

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
bundle memory checks, local ownership, tag allocation/consumption, bounded interval DMA
including constant signed 2D strides and list/payload leases, zero sizes, cache geometry,
per-set reservations, pin/dirty restrictions, fills/flushes, ACT invalidation,
16-entry store epochs and fixed 16-cycle commit publication. A fence observes completion of prior
requests but neither consumes tags nor releases leases/publishes data.
Two new requests in one bundle must also have compatible leases.
Each request captures all decoded scalar parameters, including destinations,
row/stride registers and CAS expected values. The maximum footprint envelope is
separate from possible actual extent/progress and publication work. Variable
endpoints currently require a proven maximum envelope; unsupported shorter
boundary cases reject instead of disappearing as assumed dynamic faults.
Zero factors avoid list/endpoint reads; resident fills and clean flushes retain
leases/tags while completing without external work.

Speculative provenance survives arithmetic, copies, predicates, predicated
assignments and branch/counter aliases. Before observable/dependent effects,
the builtin checker requires a matching poison/alias check and a checked upper
bounds condition for the captured address. Checks do not fabricate bounds or
alias facts. The current bounds recognizer is deliberately limited to supported
unsigned address comparisons with enough room for the complete byte footprint.
Recovery paths are analyzed. ACT eviction drops validation and never stalls.
Annotated `ld.a`/`ld.sa` require alias checks, and `chk.s` cannot supply one.
Memory writes invalidate ACT facts across banks, with commit invalidation at
publication. Eager abstract store/cache invalidation may add recovery paths;
bank-local affine names cannot justify cross-bank validation or disjointness.

The unified deployment relation carries actual fixed-interleave phase and
switch-on-wait owner, idle opportunities, blocking and wakeups, outstanding
writebacks and DMA/commit service calendars. It explores eligible response orders
and models the dedicated wait-result path independently from normal writebacks.
The checker sums actual simultaneous reservations in each reachable joint state,
checks shared capacity/leases/accesses and derives report peaks from those same
states. Unrelated per-thread maxima are no longer added. Ownership grants,
complete cross-core/interrupt policies and multi-image deployments were subsequent milestones, now implemented; final acceptance remains
separate Step 3 work.

F waits retain possible pending/completed/error outcomes. T waits preserve original
budget identity, hide early responses and latch deadline success before interrupts.
Large timing values widen without absolute-cycle enumeration. Suspended request,
preparation and deadline facts advance during modeled handler cycles; saved nop/
branch delay remains frozen. No host-servicing time transition exists.
Latched external errors retain their exact nominal allocation across interruption.
Trap entry snapshots tag/origin/progress/effect evidence, which survives tag
discard and is exposed through read-only fault views and conservative ERROR_TAG/
ERROR_PROGRESS values. Hardware generation bits are never inferred from nominal
labels. Pending/terminal status unions explore both ordered completion cases;
an independent 49-pair oracle guards against losing later-request completions.
Discarding another completed/error request also retains a checked history record.
Wait references cannot disappear behind a policy annotation. Owner decisions
cover both ready and blocking alternatives, including zero-size publication.
The [execution-content identity](v1-execution-binding.md) supplies noncircular
contract binding; the identity alone is not a resume contract or execution approval.

## Canonical resume contracts

The [format-4 producer](v1-resume-contracts.md) retains complete checked joint
facts and independently checked return edges. It binds immutable original fault/
handler origins, preserves alias relationships without inference normalization,
and validates every persisted digest, including unused handlers. Metadata
authoring uses `resume-contracts-v1`; strict `verify-v1` rejects stale claims.
A matching claim does not discharge concrete runtime/authorization obligations.
The [format reference](v1-resume-contract-format.md) specifies every field.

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
Additional independent oracles challenge 295,936 numeric inclusion pairs,
745 exact DMA products across 144 geometry cases, and 48 reduced joint schedules
(44 accepted, four actual port conflicts rejected). Variable-size wait tests
reject early reads that would be hidden by assuming the maximum transfer delay.

## Still required for the full-verifier gate

- Engine/installer enforcement of the implemented recovery permissions and
  concrete runtime `validate_resume` interface; this remains subsequent execution
  work, outside Step 3D. A match never constructs image approval.
- Final acceptance of the implemented immutable approval and joint multi-image
  pipeline before enabling production approval.
- Broader transition-oracle and all-family/system positive evidence,
  followed by the complete acceptance suite and refreshed reports/archive.

These are implementation limits, not alterations to the architectural contract.
A passing checked report is not a substitute for the unfinished approval gate.

The [Step 2 state-model replacement](v1-step2-progress.md) is scoped separately
from these completion gates. A modeled retry or external ownership proposal alone
grants no permission; the corresponding checked policy must establish it.
The [five-area record](v1-verification-areas.md) keeps these remaining obligations
separate from the completed [Step 2 checkpoint](../reports/v1-step2-gate.json).

## Static handler admission increment

[Policy revision 1](v1-handler-policy.md), introduced at checker revision 5, audits
the handler subset before every special dispatcher and definite-fault shortcut.
It validates active trap-bank privilege/mapping and produces exact-input-bound
site/effect evidence from the sealed joint graph. It does not authorize concrete
repairs, retired-request replay or runtime resumption by itself. This historical
increment used state-model revision 5. The subsequent recovery matcher and A/C
increment retain legacy engines, compiler defaults and the closed approval gate.

## Concrete recovery and cache increment

[Concrete resume matching](v1-runtime-resume.md) now checks original retry, saved
explicit delay, original wait and authorized quiet alternate returns against one
complete checked deployment alternative. Host retries have typed checked edges
and one explicit fetch cycle. Static recovery/discard permissions derive from
sealed predecessors; every actual return requires its concrete contract check.
The verifier-layer Area D gate is recorded separately from engine enforcement.

[Cache proofs](v1-cache-analysis.md) add bounded occupied-way facts, multiway
residency and known hit/miss effects. Unknown outcomes retain conservative
alternatives. The subsequent A/C gate completes remote ownership and cache
progress. The subsequent B/E gate completes the supported bounds/loop proofs;
immutable image approval is implemented behind its final production gate.

## Memory/deployment gate

Areas A and C are completed at the verification layer; see the
[source-bound checkpoint](../reports/v1-step3-ac-gate.json) and
[documented conservative contract](v1-ac-completion.md). Generation-bound
handoffs, physical receiver leases, cached backing/freshness, known-list words,
fixed word publication and inactive instruction staging use the production
analysis and checker. Terminal mailbox errors preserve committed enqueues.
Fault shortcuts cannot bypass pending operand reads or quiet-point obligations.
The [B/E gate](../reports/v1-step3-be-gate.json) completes Step 3. Its
[obligation matrix](v1-be-completion.md) records supported techniques and
conservative rejection limits. Step 4 implementation is now recorded in its separate checkpoint; final production approval remains gated.

## Step 4 implementation

Step 4 introduced [immutable joint deployment admission](v1-approval-design.md).
The current qualification increment uses state model 14, checker 14 and contract
format 6. The Step 4 checkpoint
supersedes older status paragraphs above: multi-image analysis and private approval
construction are implemented, while the separate final full-verifier gate remains
closed. `verify-v1` accepts an ELF or canonical deployment manifest and prints
non-authoritative checked evidence before reporting the closed gate.
