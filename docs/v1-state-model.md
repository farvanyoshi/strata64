# Unified verifier state model — revision 3

This document describes abstract verification machinery. It does not describe a
third simulator or grant execution approval. Revision 2 replaces the old
per-context partial `State` and the separate mutable entry/wait proposals.

Revision 3 adds separate possible DMA extents and maximum reservation envelopes,
complete decoded scalar-parameter capture, and size-dependent publication covering
every permitted duration. The analysis environment identity changes, so earlier
facts cannot be reused. The historical [Step 2 gate](../reports/v1-step2-gate.json)
remains pinned to revision 2.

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

Inference proposes facts. The checker independently derives bootstrap, recomputes
all successor kinds, checks coverage and subset preservation, and rejects entry
islands without a bootstrap predecessor path. Its subset tests do not invoke
inference join/widening. Historical unreachable partitions are removed before
checking. Annotations still require their separate semantic checks, including
rejection of range claims about values with pending writeback.

The default shared budget is one million expansions. Existing limits remain:
4,096 partitions per enabled context, 256 guarded alternatives, 64 speculative
origins per value/state and 4,096 dependency atoms. Deterministic conservative
storage estimates additionally cap retained state/index/projection storage at
512 MiB and transition scratch at 32 MiB. `VerificationOptions` can lower or raise
explicit budgets. These estimates are limits on accounted storage, not OS RSS
measurements. Exhaustion produces an error and no approval.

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

Handler authorization, repair permission, canonical persisted resume contracts,
runtime `validate_resume`, remote-local handoff proofs, executable installation,
full combined deployment approval and the five Step 3 proof areas remain separate.
The full verifier gate stays closed. Legacy scalar verification, binaries,
compiler defaults, RTL and both scalar simulators retain their existing behavior.

## Reproduce validation

From the repository root:

```sh
cargo test --offline
cargo clippy --offline --all-targets -- -D warnings
cargo test --offline --lib v1::verify::tests -- --nocapture
python3 scripts/check.py > build/check-v02.log 2>&1
python3 scripts/report_v1_foundation.py
python3 scripts/report_v1_verifier.py --from-acceptance-log
python3 scripts/package.py
```

The state-model log records supplemental mailbox/branch-delay cases as well as
48 independent boundary scenarios (108 observations). Current reports retain
`full_verifier_complete=false` and `execution_approval_available=false`.
Acceptance binds the exact analysis/test/catalog/profile/Cargo source hashes and
rejects source changes during the run. Report generation may reuse that bound
run's oracle output; it does not repeat the long randomized tests unnecessarily.
