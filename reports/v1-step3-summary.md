# Step 3 verifier progress

Step 2 remains complete at its historical source-bound checkpoint. The current
increment uses state-model revision 7, checker revision 9 and resume-contract
format 3. Full executable approval remains unavailable.

The current acceptance report records **283 Rust tests (200 V1, 83 legacy)** and
all **33 acceptance stages**, including strict Clippy, specification/generated
checks, compiler/runtime/RTL comparisons and both RTL lints. The verifier report
binds the exact source bytes and independent-oracle output. Historical Step 2
reports remain unchanged.

| Area | Current result | Remaining |
|---|---|---|
| A: memory/DMA/cache | Bounded DMA geometry, leases and tag lifetimes; multiway occupied-way bounds; known hit/miss effects and conservative unknown outcomes | Remote receiver grants, fuller dirty-victim/progress outcomes, broader address relations and instruction-family evidence |
| B: speculation/bounds | Physical dependencies, supported unsigned bounds, recovery, ACT invalidation and epochs | Broader joins/loops, ACT/SSB forwarding/commit proofs and comprehensive challenges |
| C: deployment resources | Checked joint calendars, real phases/owners, waits/wakeups, leases, mailbox state and independently checked producer-side handoff facts | Independently checked handoff protocols, remote/cache synchronization, staging permissions and broader cross-core interrupt/completion evidence |
| D: handler/resume | **Verification-layer gate complete**: checked recovery/discard policy, concrete whole-deployment matching, host retry transitions and original wait/delay preservation | Engine capture adapters/enforcement and installer transitions remain subsequent execution work |
| E: asserted proofs | Four semantic annotation kinds checked after independent invariant validation | Broader arithmetic/alias/loop/speculation forms and complete adversarial evidence |

## Recovery delivery

`ResumeStateView` borrows one immutable, trusted concrete deployment capture. A
host may propose scalar, complete-vector, predicate, branch, LC/EC/RRB and poison
repairs only for the selected suspended bank. The matcher checks one complete
joint alternative, including the handler and other contexts, retained resources,
calendars and ownership. There is no per-context alternative mixing.

Request and wait wire generations map consistently to nominal proof identities.
Original wait budgets/deadlines, saved explicit delays, selected failures and
all terminal discard histories survive repairs. Terminal external errors cannot
be converted into automatic retry, discarded allocations cannot be consumed, and
irreversible effects cannot be erased. Compatible repairs produce immutable
match information bound to the capture, proposed state, epoch, context and PC;
they do not produce `VerifiedImage` or execute a return.

Static permissions derive from the sealed checked graph. Every handler return
and host retry retains typed source evidence and a required concrete resume
check. Host service itself contributes no modeled time; returning adds one
explicit fetch cycle. That fetch supplies an interrupted wait's minimum retry
cycle, so latched success/error is handled at fetch completion without a second
minimum or renewed deadline. Saved nop/branch delay resumes afterward.

Positive evidence includes all four recovery kinds, a literal concrete snapshot
constructed independently of inference, compatible range and full-vector repairs,
partial external-error recovery, two-context contracts and host retry. Adversarial
evidence includes 12 recovery-policy mutations, 13 host-edge mutations, nine
repaired-bank mutations, stale generations, deadlines/delays, preparations,
complete-joint mismatches, bindings/epochs and budget/memory exhaustion. Four
independent resumed-wait cases challenge publication at fetch completion.

## Cache and fault delivery

A cache set's occupied-way upper bound is separate from its guaranteed resident
identities. Invalid-way fills retain known residents; uncertain full-set victim
choices forget unpinned guarantees. Known-present invalidation reduces occupancy;
unknown invalidation cannot invent free ways. Pinning retains the normative
one-pin-per-set limit. Canonical facts and independent inclusion retain the
bounds; concrete captures require exact physical counts.

Proven cache misses preserve destination value, poison and ACT identity, and
stores that miss do not dirty absent lines. Known hits and unknown outcomes keep
their defined predicate and readiness effects. An independent physical-way oracle
checks 32 traces over one through four ways and both LRU and round-robin ordering.
Three forged-bound certificates, canonical-field mutations, concrete-cache
mutations and four hit/miss programs add positive and adversarial evidence.
Area A is still open for the remaining complete cache/resource obligations.

An independent 371-case address oracle challenges removal of impossible Data
fault paths. Proven bounds/alignment do not remove mandatory issue checks,
ownership/lease checks, poison faults or permitted invalid-address outcomes.
Effect-free undeployed-core issue substeps are folded without losing stopped
host boundaries or modeled cycles. Existing partition and expansion limits stay.

Compiler defaults, legacy scalar engines and RTL remain unchanged. A, B, C and E
and Step 4's immutable approval API remain open; the full-verifier gate is closed.
The external-solver roadmap remains future work, and external requests still
fail explicitly without fallback.

## Producer proof continuation

The next A/C increment validates producer declarations against final allocation
and consuming-wait bytes, current ownership and captured minimum actual extents.
Four direction/thread-mode positives pass. A fence, an inferred short transfer,
an unreachable declaration, eight forged claims and changed input/budget limits
reject. The evidence stays separate from pending release/acquire permissions;
external proposals remain unresolved and cannot grant receiver access. The
[historical D checkpoint](v1-step3-d-gate.json) retains its original 280-test
source identity and log; current acceptance covers the later producer increment.
