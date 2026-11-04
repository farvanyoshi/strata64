# Verifier foundation and Step 3 increment

Step 2 is complete. Its [historical checkpoint](v1-step2-gate.json) binds the
tested commit, source hashes and full regression log: 203 Rust tests and 33
stages, including strict Clippy, specification/generated checks and both RTL
lints. Independent invariant checking is recorded in its own earlier checkpoint.

Current code uses state-model revision 5/checker revision 5. The
[current verifier evidence](v1-verifier-progress.json) binds the later source
bytes and acceptance output. It still records no execution approval.
Final acceptance passes 258 Rust tests (175 V1, 83 legacy) and all 33 stages,
including strict linting, generated/specification checks and both RTL lints.

The final checker audit removes key construction from raw memory accounting and
validates the entire certificate payload before inspecting proposed keys. An
adversarial certificate containing both an early mismatching key and a later
malformed state must diagnose the malformed payload first. Storage accounting
uses bounded per-component allowances and does not normalize untrusted names.

| Step 3 area | Delivered increment | Remaining gate |
|---|---|---|
| A: memory/DMA/cache | Bounded nonwrapping interval products, signed-stride/list envelopes, all decoded scalar parameters captured, separate actual extents and maximum leases, zero-factor/no-op handling, size-dependent publication | Remote grants, fuller cache-progress/outcome analysis, broader endpoint proofs and all-family evidence |
| B: speculation/bounds | Annotated `ld.a` and `ld.sa` checked consistently; `chk.s` cannot validate aliasing; local/commit/DMA publication invalidates ACT across banks | Broader bounds/recovery/ACT/SSB proofs and comprehensive positive/system evidence |
| C: deployment resources | Actual joint-state calendars, simultaneous leases and accesses replace sums of thread maxima; report peaks retain actual phase | Ownership protocols, complete interrupt/completion policies and combined multi-image deployment |
| D: handler/resume | Checked cancellation/drain/banks/deadlines, selected error evidence and all terminal-discard histories, read-only fault views, canonical checked joint-state contracts/digests and static handler admission/evidence | Recovery/interrupt authorization, authorized recovery policy and runtime `validate_resume` |
| E: proof assertions | Unnecessary variable-DMA disjointness claims are checked and cannot bypass the proof relation | Broader arithmetic/loop/bounds techniques and final all-kind adversarial gate |

The new reduced oracles cover 144 geometry cases/745 concrete exact products,
252 variable-duration cases, and 48 joint schedules (44 accepted, four actual
collisions rejected). They complement the existing 295,936 inclusion comparisons,
48 boundary scenarios/108 observations, seeded integer/DMA schedules and encoded
mutations. None is a complete V1 execution engine.

A variable transfer cannot borrow the maximum-size transfer's longer latency to
hide an early read. The regression puts a multiply before a variable-size wait
and requires rejection of the shorter path. A boundary case that may succeed
with fewer bytes rejects as an unsupported proof, rather than disappearing as
an assumed dynamic fault. Overlapping read leases can be safe while an asserted
byte-disjointness claim about them remains false and must reject.

Compiler defaults, legacy scalar engines and RTL remain unchanged. Full-verifier
approval, shared installation/replay interfaces and both V1 engines remain
separate open work. The solver roadmap is present; external selection still
fails explicitly and no external adapter or placeholder feature is claimed.

The recovery increment also fixes merged request-prefix completion coverage,
checks 49 abstract status-mask pairs against concrete ordered states, and verifies
that a successful fence cannot hide unconsumed tags. Hardware generation bits
remain unknown; nominal proof labels are never exposed as wire generations.

Additional reduced evidence covers seven owner-decision status masks, four
first-boundary completion scenarios across F/T-W1, 663,552 concrete mask results
and eight forged discard histories. Positive recovery
includes unreported earlier errors as well as the selected failing request.
Three execution-binding tests vary content, permissions, addresses, metadata and
ELF zero-fill boundaries; changing a claimed resume digest changes exact-image
binding while leaving execution-content identity stable. These are tested
foundations for Area D. Format-1 canonical contracts and persisted digest
validation are now implemented; runtime authorization remains open.

The current contract increment retains immutable fault/dispatch origins, complete
checked joint states and typed return edges. It independently validates return
provenance, emits canonical fact catalogs and checks every persisted handler
digest, including unused declarations. Evidence includes 56 state-encoding
mutations, five forged return records, consistent nominal/affine renaming,
regeneration without a digest fixed point, two-context contracts, TVEC changes,
quiet alternates and explicit budget/storage exhaustion. All five Step 3 area
gates remain open.

Static handler policy revision 1 now applies before every dispatcher and known
fault shortcut, with exhaustive opcode classification, protected trap privilege
and mapping, and checked original-handler/context/site evidence. Thirty-one
forbidden-dispatch fixtures reject, including loop aliases and speculation checks.
Positive fixtures cover trap-stack memory, arithmetic, saved-window access and
unprepared native calls/returns. Dynamic handler faults still stop as DoubleFault.

Common-control reads now participate in ordinary predicated bundle transfer
from the pre-issue snapshot, rather than a last-instruction overwrite. Eight
guard/slot decisions, unknown guards, simultaneous predicate writes, changed
budgets and saved-window reads pass. Inactive destinations and speculative guard
dependencies remain intact; reachable timing violations cannot be erased.
