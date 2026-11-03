# Step 3 verification areas

Step 2 supplies checked state transitions and inference validation. These five
areas add the policies needed for full execution approval. None is marked
complete merely because its state is represented or its negative tests reject.
`CheckedReport` remains non-authoritative; the full-verifier gate stays closed.

| Area | Existing checked foundation | Remaining completion obligations |
|---|---|---|
| A: memory, DMA and cache | Local access envelopes, bounded interval DMA/list/2D geometry, complete captured scalar parameters, separate extent/publication facts, ownership exclusions, consuming waits versus fences, cache reservations/pinning/dirty summaries, fixed commit services | Remote-local grants, complete possible cache outcomes/progress and all-family positive evidence; broader relational endpoint proofs |
| B: speculation and bounds | Physical dependency chains, poison, supported unsigned bounds, matching checks, recovery paths, ACT invalidation and epochs | Broader bounds/dominance proofs, independent ACT/SSB challenges, all invalidation/publication paths and explicit proof limits |
| C: deployment resources | Unified core-cycle phase, switch owner, shared writeback/service calendars, waits/wakeups and mailboxes | Remove unnecessary universal-envelope rejection using checked joint states; validate ownership/handoff protocols and all allowed cross-core/completion orders |
| D: handlers and resume | Cancel/drain/separate banks, original waits/delays, retry/alternate transitions and repair invalidations | Handler authorization, canonical versioned resume contracts/digests, failing-request/irreversibility descriptors and runtime `validate_resume` |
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
