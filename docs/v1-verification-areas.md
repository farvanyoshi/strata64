# Step 3 verification areas

Step 2 is complete. All five Step 3 areas have verification-layer completion
recorded by the [B/E source-bound gate](../reports/v1-step3-be-gate.json), with
historical [A/C evidence](../reports/v1-step3-ac-gate.json) and the
[D checkpoint](../reports/v1-step3-d-gate.json) preserved.
`CheckedReport` is diagnostic evidence. Public static approval is covered by
the [final verifier gate](v1-final-acceptance.md).

| Area | Checked implementation | Remaining completion obligations |
|---|---|---|
| A: memory, DMA and cache | All-family footprints, nonwrapping linear/list/2D geometry, tracked list contents, physical remote leases, cache residency/outcomes/pins/dirty eviction/progress, fixed publication and commit services | Gate complete within documented builtin proof limits; numerical execution remains engine work |
| B: speculation and bounds | Physical dependency chains, poison, supported unsigned bounds, matching ld.s/ld.a/ld.sa checks, recovery paths, cross-bank ACT invalidation and epochs | Gate complete within builtin proof limits; see the B/E obligation matrix |
| C: deployment resources | Joint writeback/lease/access proofs, both threading modes, two cores/eight contexts, checked producer/release/acquire, terminal token consumption, cross-core interrupts and inactive instruction staging | Gate complete within documented builtin proof limits. Step 4 adds combined multi-image approval. |
| D: handlers and resume | Checked cancellation/drain/repair/retry/discard, original waits/delays, canonical contracts and concrete joint-state matcher | Verification-layer gate complete; engine capture adapters/enforcement remain subsequent work |
| E: asserted proof facts | All four parsed kinds semantically checked after invariant checking; stale/unreachable claims reject | Gate complete for the four schemas within documented builtin proof techniques |

## Variable-size memory proof boundary

A variable transfer's maximum leased footprint and its possible actual extent
are different facts. Treating the maximum as the actual completion size can
invent delay, remove an earlier continuation and unsafely make a later register
read appear ready. Captured command parameters must survive source-register
rewrites. Successful progress and publication must cover every possible actual
size, including zero, without silently strengthening a byte/count bound.

The builtin extension uses nonwrapping interval products and conservative
maximum footprint envelopes. A zero count or block size short-circuits endpoint
and list reads while retaining scalar parameter/poison capture. Unsupported
variable endpoints must reject explicitly; they must not be converted into a
guaranteed dynamic fault that removes a possible successful short transfer.

Rows use a checked constant signed stride and known initial source; their extreme
starts bound every intermediate row. Lists hold a maximum-size read lease along
with the payload's read/write lease. List entries require independently derived
aligned word facts; unknown entries reject. Word publication occurs at Fixed,
and every possible overlapping writer invalidates the guarantees.
Local/global variable endpoints require the entire maximum envelope to
fit its region and declared ownership. Fixed-size invalid accesses retain dynamic
fault behavior. The builtin proof can conservatively reject a safe shorter case
at a boundary; it cannot discard it as an assumed failure.

Publication work is measured in bytes, separately from core-cycle delays.
Zero/positive service-work partitions preserve the earliest possible completion
without creating a state for each small byte count. Conservative joins may add
completion alternatives; the required early-read regression rejects reliance on
the maximum transfer's longer delay. Resident fills and clean flushes retain
their tag/set leases while completing without external work.

This proof strategy intentionally does not require an external solver. The
[solver roadmap](external-proof-solver.md) remains future work and an explicit
external selection still fails without fallback.

## Joint-state resource boundary

The independent checker sums the active and suspended banks' reservations in
each reachable state, checks their real shared capacity and derives report peaks
from those same states. It no longer adds unrelated per-thread maxima. Pending
requests and commit leases must be mutually compatible; every issued access is
checked against other banks' retained leases. Affine identities are scoped to a
bank, so an equal numeric symbol in another bank cannot prove disjointness.

A reduced concrete scheduler challenges 48 fixed-interleave/switch-owner cases
over two cores and multiple explicit nop durations, including startup and idle
opportunities. It accepts 44 safe cases and rejects four actual shared-port
collisions. It shares no verifier transitions, resource calendars or latency
tables. Remote grants, checked release/acquire and cross-core interruption are now
covered by the A/C gate. Combined multi-image analysis remains Step 4.

Switch-on-wait treats a joined success/pending response as two possible owner
decisions. A successful zero-publication path may retain the issuer; a blocking
alternative yields and a later response cannot preempt the selected owner.
The first boundary can itself finish a one-cycle wait, including T with W=1.
A deferred-owner alternative preserves that path without inventing an early
response; a still-blocked context selects its successor at the next opportunity.
Publication's zero/positive split is made before this decision, including DMA
commands whose maximum envelope is positive but whose actual size can be zero.
Fixed-interleave opportunities remain fixed regardless of either alternative.

## Recovery policy boundary

[Recovery evidence](v1-recovery-evidence.md) now retains other discarded requests'
terminal states and effects, including errors not selected by the failed fence.
Eight certificate mutations challenge history, identities, progress and origins.
A pending wait whose allocation was discarded cannot silently finish or obtain a
new deadline. Discard history is evidence for future authorization, not permission
to undo external effects or retry retired work.

The implemented [execution-content identity](v1-execution-binding.md) resolves
the circular binding between a claimed handler digest and its exact image hash.
It binds materialized content/deployment/control without the digest claim. Exact
image binding remains mandatory. The [remaining design](v1-resume-contract-design.md)
now records canonical checked-state derivation as complete. Checked recovery permissions and the [concrete matcher](v1-runtime-resume.md)
now consume these contracts. Runtime adapters and enforcement remain engine work.

## Speculation and assertion refinements

Annotated `ld.a` origins are accepted by certificate structure validation under
the same checked bounds/check rules as inference. They require `chk.a`; `chk.s`
does not establish alias validation. Both `ld.a` and `ld.sa` have positive and
forged-check tests. A local memory write invalidates overlapping ACT facts in
all banks; commit does this again at publication, and DMA does it on consuming
publication. Store/cache-hit invalidation may occur eagerly in the abstract
relation, adding possible recovery paths without inventing validation. Affine
names never establish an address relationship across banks.

Assertions remain checked even when ordinary resource analysis already accepts
the program. Two variable-sized outbound DMA requests may safely share a read
lease; an asserted byte-disjointness claim about those overlapping reads must
still reject. Moving the second source to an independently disjoint envelope
accepts that claim. This is additional Area E evidence, not completion of its
broader loop/arithmetic proof work.

## Static handler admission

The [handler policy](v1-handler-policy.md) now rejects forbidden commands before
wait, trap, special-register, return and definite-fault dispatch. Speculation
checks and loop-state aliases no longer bypass the subset. Positive checked
evidence covers trap-stack memory, arithmetic, special repair and unprepared
native control; invalid ordinary operations retain terminal DoubleFault behavior.
A potential PRIV drop cannot leave a suspended bank inside user execution.
Read-only policy evidence binds exact inputs and checked original handler paths.
Checked recovery policy and concrete matching are now implemented in
[v1-runtime-resume.md](v1-runtime-resume.md). They do not construct image approval.

Common special-register reads now enter ordinary predicated transfer semantics
from a pre-issue snapshot. Both I-slot positions, simultaneous predicate writes,
false/unknown guards, current wait budgets and saved physical-window values are
covered. Removing the old post-issue overwrite also preserves speculative guard
provenance; a dependent control transfer still requires validation.

## Recovery completion boundary

Recovery evidence is derived after independent invariant and annotation checks.
Every decoded handler return and stopped host retry retains a full checked source
alternative; each actual return requires `DynamicCheckKind::ResumeContract`.
Typed edges and terminal-discard history replace unresolved recovery-history
strings. A stale persisted handler digest still rejects strict analysis.

The concrete API rejects incompatible repairs, abstract captures, malformed
register mappings, generation aliasing, lost leases/errors/history, invented
preparations, changed wait budgets and scheduler mismatches. One complete joint
state must match; independently selecting per-context alternatives is forbidden.
A literal concrete trap capture tests matching without constructing runtime
values from inference. Independent reduced boundary/address oracles, 12 forged
recovery permissions, 13 host-edge mutations and nine repaired-bank mutations
challenge the policy and timing. Full vectors are bound to proposed-state hashes.

The original return fetch supplies the interrupted wait's minimum retry cycle.
An already-latched result publishes at fetch completion; a latched error faults
before exposure. No second minimum or fresh deadline is introduced. Saved nop
and branch delays remain frozen until restoration. Host wall time remains absent.

The [B/E matrix](v1-be-completion.md) records the completed evidence. The
[final verifier gate](v1-final-acceptance.md) covers immutable deployment approval.

## Cache residency and outcomes

[The cache domain](v1-cache-analysis.md) now retains an occupied-way upper bound
per set. Empty-way fills preserve known residents, resident tagged no-op fills
preserve the set, and unknown full-set victim choices conservatively forget
unpinned guarantees. Pinning remains limited to one way per set. Proven misses
preserve data, poison and ACT identity and do not dirty an absent line. Unknown
outcomes keep both paths. Thirty-two independent physical-way traces cover
one through four ways and LRU/RR ordering; forged occupancy bounds, canonical
encoding and concrete capture counts have separate challenges. The subsequent A/C gate adds remote, progress and all-family evidence.

## Producer-side handoff evidence

[Producer proofs](v1-handoff-proofs.md) now decode the allocation and consuming
wait independently against the sealed graph. Four positive direction/thread-mode
cases, eight forged-source mutations, a fence claim, an inferred zero/short
transfer and an unreachable claim are tested. Checked minimum actual extent is
required; maximum lease size is insufficient. Input binding and work/storage
limits apply. `CheckedReport.producer_evidence` is read-only and confers no
receiver rights. The completed A/C increment adds release-message generation, acquire receipts,
cache freshness, remote grants and inactive staging permissions.

## A/C completion and limits

The [implementation contract](v1-ac-completion.md), [handoff protocol](v1-handoff-proofs.md)
and [cache domain](v1-cache-analysis.md) document every supported transition and
conservative limit. The gate covers final decoded bytes, checked proposal sites,
static and dynamic fault distinctions, pending local-word publication, leases in
physical receiver spaces, atomic mailbox errors and complete canonical facts.
No annotation grants ownership, makes staged bytes executable or changes a wait
budget. Unknown ownership never becomes access permission.

Positive evidence includes 26 ordinary/global/DMA instruction-family cases,
six remote DMA families including overlap-copy and negative strides, four
handoff mode/core combinations, all eight contexts in F/T and both scheduling
modes, full default cache geometry, dirty victim prefixes, stale copies and
interrupted consuming receives. Reduced oracles and forged certificates challenge
permissions and references. Large interrupt/cache-reacquire fixtures use explicit
4,000,000 expansions and 2 GiB retained-state budgets; defaults remain unchanged.
Exhaustion, unproved list/routing/alias facts and unsupported protocol recurrence
reject. Inactive staging grants no executable permission. Installation and both
full V1 engines remain subsequent work.

## B/E completion

Nominal issue generations replace PC-only dependency identity. Signed/scaled
relations and predicate outcome facts establish bounds on checked paths. ACT
validity/possible absence, retained/reload age, ordered store-data forwarding and
recovery obligation lifetimes now use the same independently checked graph.
Assertions inspect complete joint facts, including lists/cache/ownership; natural
scalar rankings and counted preservation use checked initialization and edges.
The [contract and matrix](v1-be-completion.md) describe every gate and conservative
limit. Step 4, the final verifier gate, installation/replay and both V1 engines
remain separate subsequent work.
