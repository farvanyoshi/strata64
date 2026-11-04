# Step 3 verification areas

Step 2 supplies checked state transitions and inference validation. These five
areas add the policies needed for full execution approval. None is marked
complete merely because its state is represented or its negative tests reject.
`CheckedReport` remains non-authoritative; the full-verifier gate stays closed.

| Area | Existing checked foundation | Remaining completion obligations |
|---|---|---|
| A: memory, DMA and cache | Local access envelopes, bounded interval DMA/list/2D geometry, complete captured scalar parameters, separate extent/publication facts, ownership exclusions, consuming waits versus fences, cache reservations/pinning/dirty summaries, fixed commit services | Remote-local grants, complete possible cache outcomes/progress and all-family positive evidence; broader relational endpoint proofs |
| B: speculation and bounds | Physical dependency chains, poison, supported unsigned bounds, matching ld.s/ld.a/ld.sa checks, recovery paths, cross-bank ACT invalidation and epochs | Broader bounds/dominance proofs, complete ACT/SSB challenges and all-family positive evidence |
| C: deployment resources | Checked joint-state writeback/lease/access obligations, actual core-cycle phase and switch owner, separate service calendars, waits/wakeups and mailboxes | Validate ownership/handoff protocols and complete cross-core/completion/interrupt policies and evidence |
| D: handlers and resume | Cancel/drain/separate banks, original waits/delays, selected external-error evidence and bounded histories for all discarded terminal requests, read-only fault views, checked canonical contracts and persisted digests, immutable fault/handler origins, retry/alternate transitions, repair invalidations and static handler subset admission before every dispatcher | Recovery/interrupt authorization, authorized discard/recovery policy and runtime `validate_resume` |
| E: asserted proof facts | All four parsed kinds checked after invariant checking; stale/unreachable claims reject | Broader arithmetic/alias/loop/speculation reasoning and independent positive/adversarial coverage for every supported form |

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
with the payload's read/write lease. List entries remain external engine checks.
Local/global variable endpoints currently require the entire maximum envelope to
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
tables. Remote grants, authorization, broad interrupt/completion protocols and
multi-image deployments remain required before Area C can close.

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
now records canonical checked-state derivation as complete. Handler authorization
and concrete runtime resume matching remain required before Area D can close.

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
Concrete recovery and resume authorization remain open.

Common special-register reads now enter ordinary predicated transfer semantics
from a pre-issue snapshot. Both I-slot positions, simultaneous predicate writes,
false/unknown guards, current wait budgets and saved physical-window values are
covered. Removing the old post-issue overwrite also preserves speculative guard
provenance; a dependent control transfer still requires validation.
