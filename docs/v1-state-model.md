# Unified verifier state model

This document describes abstract verification machinery. It does not describe a
third simulator or grant execution approval. Revision 2 replaces the old
per-context partial `State` and the separate mutable entry/wait proposals.
The [final verifier audit](v1-final-acceptance.md) records subsequent changes
through revision 15. Revision 16 reserves shared DMA service in fixed and
external order. It retains exact service whenever an arriving response can
use it. Otherwise, the next fixed phase resets the unobserved remainder, and
the checker accepts any concrete value within the profile budget.

Revision 3 adds separate possible DMA extents and maximum reservation envelopes,
complete decoded scalar-parameter capture, and size-dependent publication covering
every permitted duration. The analysis environment identity changes, so earlier
facts cannot be reused. The historical [Step 2 gate](../reports/v1-step2-gate.json)
remains pinned to revision 2.

Revision 4 retains a selected external-error identity in the original wait and
snapshots its tag, issue/wait sites, operation, progress units/range and possible
irreversible effects at trap entry. The snapshot survives tag discard; nominal
renaming includes its references. ERROR_TAG generation bits stay unknown rather
than using analysis labels as hardware generations. See
[recovery evidence](v1-recovery-evidence.md).
Revision 4 also retains bounded histories for every handler-discarded terminal
request, including unreported errors. Their progress/status/effects remain
checked facts after the tag/leases are released; they cannot replay a request.

Revision 5 retains immutable original fault/interrupt and handler-entry PCs,
separate from writable EPC/TVEC and the pending restart PC. The checker compares
these origins on every incoming edge and retains the complete checked graph for
[canonical resume contracts](v1-resume-contracts.md). The historical Step 2 gate
remains unchanged; revision 5 is a later Step 3 extension.

Revision 6 adds checked zero-time host retry edges followed by one explicit
fetch cycle. Recovery obligations now use typed checked edges, terminal histories
and concrete contracts rather than history strings that duplicate partitions.
An interrupted wait publishes at fetch completion when its original conditions
are met; the minimum is not renewed. Effect-free undeployed-core issue substeps
are folded while preserving stopped-context host boundaries. Numerically proven
valid addresses no longer invent impossible Data traps; mandatory checks remain.

Revision 7 adds per-set occupied-way upper bounds and guaranteed cache outcome
reasoning. Invalid-way fills retain existing residents; proven misses preserve
value/poison/ACT identity and do not dirty a line. Unknown outcomes still retain
both possibilities. [Cache proof details](v1-cache-analysis.md) record the domain
and conservative rejection boundary.

## Exact inputs and state

`AnalysisInputs` immutably borrows the inspected image and validated profile.
Its identity includes exact image, catalog, profile, ABI, deployment, proof and
optional external-control-intention digests. No transition can substitute inputs;
join/checking rejects facts from another binding. Nominal request names and
canonical labels are internal proof identities, never hardware generations.

One `AnalysisState` contains all enabled contexts and both cores. Each context
contains physical register facts, pending destinations/writeback calendars,
privilege, active bank, entry kind, PC, execution phase and wait. A single saved
user bank carries the suspended PC, cause, retry restriction, explicit delay and
wait. A second fault stops as DoubleFault without allocating a second bank.
The saved bank carries at most 24 discarded-request records. No tag can be
discarded twice within one suspension because handlers cannot allocate work.

Resource facts include ordered request allocations, possible pending/success/error
states, captured operands, progress units/ranges and possible irreversible effects,
leases, cache reservations, ACT validation and speculative store/commit epochs.
Global facts include fixed-interleave phase, switch owner and round-robin cursor,
mailboxes, fixed-writeback/DMA/commit service reservations, declared ownership,
unknown ownership and pending transfers. Unknown ownership never grants access.
Integer interval/congruence/affine facts and poison/dependencies remain intact;
ordinary floating-point results may be numerically unknown.

## Issue and boundary relation

The production invariant worklist and the independent checking pass use the same
checked instruction/boundary relation. They no longer age an entire wait, nop or
branch in one instruction transition. Core-cycle boundaries apply, in order:

1. Fixed effects and commit publication; independent DMA publication service.
2. Eligible external responses, preserving per-context request order.
3. Wait-result/deadline latching.
4. Eligible interrupts, lowest enabled source first.
5. Uninterrupted wait publication/consumption.
6. Core issue opportunities, with fixed-interleave idle opportunities retained.

Requests issued at a boundary become externally eligible at the next boundary.
A consuming wait retains its original request allocation and budget; a fence
observes completion without consuming tags or releasing leases. Already-ready
responses remain distinct from publication. T responses remain hidden until the
original deadline; a response at that deadline is considered before timeout.
Latched success/error survives interruption. Handler cycles advance saved
preparations, requests and wait deadlines, while freezing the saved remaining
explicit nop/branch delay. Retry restores that delay; host servicing has no time
transition. Earlier fixed effects drain after cancellation, including commit;
tags, leases and open epochs remain in the saved bank.

External completion identities are exact nominal references. Retirement/reuse
cannot resolve a stale reference by tag index. Alpha-renaming consistently visits
active/saved requests, wait identities, fence sets, messages and transfer receipts.
Live request order is rank-normalized; neither an absolute cycle nor an ever-growing
request counter enters the fixed-point key.

## Finite inference and independent checking

Incompatible banks, suspension origins, allocations, epochs and ownership shapes
are separate partitions. Compatible states join every component; widening retains
possible errors, progress and resource obligations. Delays are exact within the
17-cycle pipeline horizon. Larger intervals widen with congruences modulo 64;
core scheduling phase remains explicit. DMA service alternatives retain capacity
and publication uncertainty. Unsupported timing precision rejects the obligation.
This is conservative reachability, not an exact latency report for widened paths.
Publication uses byte-work intervals and separate zero/positive partitions. It
does not apply the core-cycle near/far split to individual byte counts. This
retains earliest completions and bounds state growth without inventing a minimum
wait from a maximum-size reservation.
Merged pending/terminal request statuses explore both alternatives. A later
request may complete only after all earlier requests are refined to terminal
states. Fences explore each possible failing tag, and successful fences retain
their tags until consuming waits.
Wait-start transitions split zero/positive publication before choosing switch
ownership. A joined ready/pending response explores both retaining and yielding
the owner. A deferred-owner alternative also covers a response at the first
boundary giving D=1; it retains the pending status until the actual boundary
transition establishes success. Guaranteed already-ready paths remain distinct.
Fixed-interleave phases are unchanged. A discarded suspended wait retains its
original timing but cannot produce vacuous fence success; retry requires its
original allocations to exist.

Inference proposes facts. The checker independently derives bootstrap, recomputes
all successor kinds, checks coverage and subset preservation, and rejects entry
islands without a bootstrap predecessor path. Its subset tests do not invoke
inference join/widening. Historical unreachable partitions are removed before
checking. Annotations still require their separate semantic checks, including
rejection of range claims about values with pending writeback.

The default shared budget is one million expansions. Existing limits remain:
8,192 partitions per enabled context, 256 guarded alternatives, 64 speculative
origins per value/state and 4,096 dependency atoms. Deterministic conservative
storage estimates additionally cap retained state/index/projection storage at
512 MiB and transition scratch at 32 MiB. `VerificationOptions` can lower or raise
explicit budgets. These estimates are limits on accounted storage, not OS RSS
measurements. Exhaustion produces an error and no approval.

The [execution-content identity](v1-execution-binding.md) binds materialized
inputs without hashing claimed resume digests into themselves. Full analysis
facts still bind the exact image identity and cannot be reused merely because
two files share execution content.

## APIs and policy boundary

`EntryFacts` and `WaitView` are read-only projections derived by the unified
driver. There is no public mutable entry constructor, loose-program transition,
wait aging or host-resume method. `analyze_v1` retains its checked-evidence API;
`CheckedReport` includes the model revision and unified-state count, and cannot
become execution approval.

`analyze_state_model` runs the same inference/checking driver and exposes unresolved
Step 3 obligations separately. Optional immutable `ControlProposal` intentions
allow the model to explore declared `owned`-object transitions. They require
live lease coverage and successful consuming publication, are bound to the input
identity, and always remain unresolved ownership-authorization obligations.
Messages do not implicitly transfer ownership. The strict adapter rejects
unresolved policies; proposals are not assertions that bypass proof checks.

Checked handler and recovery permissions include the read-only concrete
[`validate_resume` interface](v1-runtime-resume.md). The
[Step 3 policies](v1-verification-areas.md) include remote-local handoffs.
The [public verifier](v1-approval-design.md) approves complete checked deployments.
Executable installation and runtime enforcement are subsequent work.

## Reproduce validation

From the repository root:

```sh
cargo test --offline
cargo clippy --offline --all-targets -- -D warnings
cargo test --offline --lib v1::verify::tests -- --nocapture
```

The state-model log records supplemental mailbox/branch-delay cases as well as
48 independent boundary scenarios (108 observations). See the
[final acceptance commands](v1-final-acceptance.md) to reproduce and package the
source-bound evidence.
Acceptance binds the exact analysis/test/catalog/profile/Cargo source hashes and
rejects source changes during the run. Report generation may reuse that bound
run's oracle output; it does not repeat the long randomized tests unnecessarily.

## Memory and handoff facts in revision 8

The authoritative state now includes generation-bound released/acquired ownership,
linear mailbox delivery tokens, guaranteed local words and latency-one pending
word publication. Pending words become committed facts at Fixed, never at issue.
Ordinary/DMA/commit writes invalidate overlapping guarantees. Unknown RAM is never
assumed zero. Known-list DMA uses these checked words and retains the list lease;
unknown list contents reject instead of delegating mandatory proofs to an engine.

Cache facts add guaranteed absence/freshness and possible remote backing lines.
Requests distinguish actual payload extent from external progress, including
victim writeback. Outbound remote writes cannot manufacture inbound wait delay.
Terminal mailbox errors preserve zero/eight-byte enqueue outcomes. Receiver
publication consumes the linear delivery authorization while retaining the
sender allocation and irreversible history. Every new component is joined,
checked independently, budgeted and included in complete format-4 contracts.

## Speculation and assertion facts in revision 9

[The B/E contract](v1-be-completion.md) records nominal bundle/slot/issue identities,
nonwrapping affine scales, predicate outcome conditions, ordered store-data
provenance and possible ACT destinations. All are checked, budgeted and bound in
format-5 resume facts. Concrete counter spill cells can retain distinct precision
partitions for counted-loop preservation; their numeric contents still come from
checked stores. They supply no permission or assumed counter value.

## Core/image deployment extension

Step 4 uses model 10, checker 12, execution-content format 2 and contract format 6.
Program, annotations, physical-origin instruction references and handlers select
the assigned core image. State identity, resources and contract alternatives bind
the whole deployment. Joint handler records carry a core key; legacy shared-image
records carry null. Old persisted contracts must be regenerated and all members
rechecked. See [the Step 4 contract and evidence matrix](v1-approval-design.md).
