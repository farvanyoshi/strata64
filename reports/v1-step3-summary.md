# Step 3 verifier progress

Step 2 is complete. The current implementation uses state model 8, checker 10
and resume-contract format 4. A, C and D are complete at the verification layer.
B and E remain open; full executable approval is unavailable.

The [A/C checkpoint](v1-step3-ac-gate.json) binds the complete passing acceptance
log, exact Rust/catalog/profile sources, scoped completion flags and proof limits.
The [historical D checkpoint](v1-step3-d-gate.json) is preserved with its original
source/revisions. Neither checkpoint is an approved executable image.

## A — memory, DMA and cache

Complete decoded footprints include ordinary/vector/gather/post-increment,
async/global/atomic, linear/copy/list/2D DMA, cache operations, SSB and commit.
Nonwrapping products and signed strides retain possible short/zero outcomes.
Known list entries come from checked aligned stores at the fixed publication
boundary; unknown RAM is not assumed zero. Lists and payloads retain leases.

Remote footprints use physical receiver spaces and checked current ownership.
Snapshot copy overlaps coalesce within the command without weakening conflicts
against other allocations. Cache analysis covers possible hits/misses/victims,
pins, dirty backing leases, partial external work, fixed inbound publication,
freshness across reacquisition and full default 128 KiB geometry. Failed fills
retain old tags/data; errors never silently clean dirty state or roll back writes.

## C — deployment resources

One checked graph combines both cores, actual interleave phases, switch owners,
waits/wakeups, fixed writes, commit and DMA service capacities, active/saved banks
and mailbox queues. Producer receipts, canonical release messages and consuming
acquires independently establish permissions. An equal old payload or enqueue
acknowledgement cannot acquire a new generation. Terminal send errors preserve
atomic zero/eight-byte enqueue outcomes; delivered messages survive sender faults.
Receiver acquisition retires the consumed linear token, retaining the sender's
allocation and irreversible history. Handler cycles preserve latched messages,
original waits and the complete joint contract.

Inactive instruction staging is supervisor-only, profile-bounded and disjoint
from all installed code/control provenance. Its leases exclude competing writes.
A consuming wait never makes those bytes executable; installation is separate.

## Evidence and limits

The gate includes all instruction-family/remote-DMA positives, forged references,
old equal messages, partial writeback prefixes, stale cache copies, two-core
interrupt/return and persisted metadata, eight contexts in all four F/T/thread
mode combinations, reduced acquire authorization and independent cache/scheduler
oracles. Existing Rust, compiler/runtime, scalar engines, RTL and lint regressions
remain part of the same 33-stage acceptance run.

Proofs are conservative. Unknown list/routing facts, unproved aliases/victims,
unsupported recurrent protocols and exhausted budgets reject explicitly. Larger
interrupt and cache-reacquire fixtures use four million expansions and 2 GiB
retained-state accounting; production defaults remain one million and 512 MiB.
Read [the detailed contract](../docs/v1-ac-completion.md) for supported protocols.

## Remaining

B needs broader bounds/dominance reasoning across joins and loops and complete
ACT/SSB recovery/forwarding/commit challenges. E needs the corresponding broader
independent range/congruence, alias, loop-bound and speculation assertion evidence.
Then Step 4 introduces immutable `VerifiedImage` approval and combined multi-image
analysis. Installer/replay interfaces, both full V1 engines and full RTL remain
subsequent work. Existing compiler defaults, scalar engines and RTL are unchanged.
