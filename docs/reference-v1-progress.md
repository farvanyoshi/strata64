# Full reference engine implementation

The requested implementation proceeds in four gated phases. Existing scalar
semantics stay in their experimental namespace; V1 support is separately exposed.
Execution logic and numerical algorithms remain independent between engines.

| Phase | Required gate | Current state |
|---|---|---|
| 1 shared foundation | Complete decoder, verifier, verified loading/deployment and interfaces | Complete at the shared-interface level, including verified executable production, epoch-bound installation and replay fixtures. |
| 2 functional interpreter | Every family plus memory/system behavior and independent oracles | Complete. [Installed-image execution](v1-functional.md) covers all 163 opcodes and checked recovery. |
| 3 cycle/event simulator | Independent pipelines/events, differential timing/system agreement | Complete at the [cycle engine gate](v1-cycle.md). The installed engine has checked recovery, independent timing and binary32 approximation evidence, and a verified `simulate-v1` entry point. |
| 4 comprehensive testing | Full conformance, negative, numerical, replay and capacity suites | [Matrix and differential harness](v1-reference-conformance.md) records exact live restore and capacity tests. Use **xhigh** for the remaining cross-context fault and service obligations and **high** for the end-to-end workloads. |

No new full-architecture execution claim is made until all gates pass. The new
architecture errata settle four wait budgets, simultaneous-cycle ordering and
independently derived resume contracts before either engine is expanded.

## Phase1 sections

| Section | Status after the scoped closure audit |
|---|---|
| Resolve specification inconsistencies | Complete: E-001–E-007 have documented decisions; behavior needed by decoding is represented consistently |
| Remove scalar assumptions from decoder/ISA representations | Complete:163 opcode entries,52 formats,typed descriptors,exact extensions,implicit register/resource effects and destination timing |
| Implement the full verifier | Complete. All 1,465 audit obligations and enabled-source acceptance passed. |
| Include shared execution interfaces | Complete. See [installation and replay](v1-installation.md). |

The closure audit found one small bookkeeping omission: prepared register
branches read their own preparation slot; native calls/returns consult all slots
before issue effects. Those resource reads are now explicit,with call b0-token
invalidation kept separate,and the catalog read lists agree. Existing encoded
words and legacy scalar behavior are unchanged. V1 catalog identity changes
because its metadata is now complete; V1 artifacts must be rebuilt.

Follow-up validation: all133 Rust tests pass,strict Clippy passes,and normative/
generated-table checks pass. This narrow metadata correction did not require
rerunning the previous33-stage compiler/RTL suite. The scope/evidence is recorded
in [v1-section-closure.json](../reports/v1-section-closure.json). Closing these two
sections does not complete the verifier,interfaces or either V1 execution engine.

## Latest validation

The [final verifier checkpoint](../reports/v1-final-verifier-checkpoint.json)
records 38 regression stages, including strict Clippy, specification and generated
checks, compiler/runtime/RTL comparisons and both RTL lints. The
[verifier evidence](../reports/v1-verifier-progress.json) records independent
concrete schedules and encoded-operand mutations. The [foundation report](../reports/v1-foundation-report.json)
records the Rust test count and completed phases. The
[reference conformance report](../reports/v1-reference-conformance-report.json)
tracks the remaining Phase 4 evidence.
The [functional memory checkpoint](../reports/v1-functional-memory-checkpoint.json)
covers the current DMA, cache, mailbox and remote-local run.
The [functional recovery checkpoint](../reports/v1-functional-recovery-checkpoint.json)
covers the succeeding trap, interrupt and checked resume run. The
[functional gate checkpoint](../reports/v1-functional-gate-checkpoint.json)
binds the final encoded inventory and cross-feature recovery evidence.

## Shared decoder increment

Catalog-backed V1 tables and separate typed decoding/encoding now cover all163
opcode entries, all100 conversion type pairs, legal typed modes, exact extension
words and implicit operand effects. Eight tests exercise535 positive instruction
variants, malformed descriptors, slot/extension limits, split post writebacks,
rotation and20,000 arbitrary-word inputs. All83 legacy tests and the eight new
tests pass; strict Clippy and generated-table checks pass. No V1 execution or
full-verifier/loading gate is claimed. Engine execution logic is not generated
or shared. Errata bytes are included in the normative catalog hash binding.

## Metadata and structural control-flow increment

Added bounded strict JSON with canonical UTF-8 encoding, duplicate-key/depth/node/
size rejection, independently tested metadata SHA-256 and structured immutable
profile parsing. Reference capacities and separate writeback/service paths are
validated; decoding also honors explicit profile slot limits. Binary-derived
control analysis covers discontiguous code regions, direct/prepared/native targets,
all return continuations, incoming preparation joins and pre-issue token snapshots.
It emits complete return bitmaps including zeros. Structural analysis deliberately
does not confer timing/resource approval or expose an execution entry point.
Six metadata/profile and six control-flow tests pass, together with the eight
codec tests and83 legacy tests (103 total); strict Clippy passes.

## Timing and deployment-input increment

Register timing analysis now tracks physical scalar/vector/predicate/branch/
counter readiness,future per-bank writeback reservations,rotating mappings,
actual predicate provenance and reduction rules,quiet entries,tag lifetimes,
SSB occupancy and16-cycle commit readiness. Nine tests cover earliest reads,
fixed interleave,rotating writes/predicate pairs,mixed reductions,poison across
exclusive writes and adversarial alternate predicate writers. The pass remains
explicitly separate from whole-deployment memory/lease/proof approval.

Deployment parsing validates four budgets,enabled contexts,sorted disjoint local
ownership and reserved per-context trap stacks. Proof-input shape/location checks
do not establish their assertions. Four deployment/proof tests and the updated
metadata/profile tests pass. Full verification and both engines remain pending.

## STRATA04 inspection increment

Added integrity/structure-only STRATA04 inspection with strict ELF bounds,
canonical manifest/proof/deployment digests,code/data/BSS regions,independently
derived control sets and complete return-bitmap hashing. Handler contracts and
overlays remain claims for later verification; this type is not runnable. Six
image tests include every truncated file prefix,4,000 mutations,tampered targets,
wrong hashes/flags/padding,BSS,handler privilege and overlay boundaries. Structured
V1 architectural cause codes and host-stop identities are data-only interfaces.
All124 Rust tests pass,including83 legacy tests; strict Clippy passes. Phase1
remains incomplete: memory/lease and whole-core proofs,validated resume contracts,
verified installation/deployment and remaining scenario/snapshot interfaces are
required before either V1 engine begins.

## Field tools and current phase gate

Lossless V1 field assembly/disassembly supports all opcode layouts and symbolic
18/12/40-bit targets relative to containing-bundle end. Symbolic preparation
reserves its extension. New asm-v1/dis-v1/machine-v1/inspect-v1 commands are opt-in;
fixture output and inspection explicitly grant no execution approval. CLI tests
cover roundtrips,legacy run/verify rejection and preservation of outputs after
source errors. Detailed syntax and limits are in reference-v1-foundation.md.

This field-tool increment preceded static approval and the shared interface gate.
This increment preceded both V1 engine milestones.

## Unified verifier implementation

The optional external-solver roadmap is recorded first, and the builtin verifier
now has a unified physical-register/range/provenance/resource model with separate
inference and inductiveness checking. Checked range/disjoint/counted-loop/
speculation annotations, DMA/cache/epoch lifetimes and joint deployment resources
have positive and negative regression evidence. This is analysis
evidence only; no execution approval or full-verifier completion is claimed.
Current capabilities and remaining gates are in [v1-verifier.md](v1-verifier.md).

## Step 2 common foundation completed

The source-bound Step 2 checkpoint uses state-model revision 2/checker revision 1.
All three subsections are complete, including independent certificate checking
and architectural fault behavior. Inference,
all instruction/boundary successors, entry derivation, partitions, joins,
widening, nominal canonicalization and the independent subset checker use one
state. Positive and negative driver tests cover every entry kind, separate banks,
cancellation/drain/commit, lifecycle/errors/progress, original wait budgets,
saved delays, scheduler ownership and explicit object-transfer intentions.
An independent reduced boundary oracle checks 48 scenarios/108 observations.

See the [contract and limits](v1-state-model.md) and
[section-level progress](v1-step2-progress.md). This closes the partial-state-model
foundation, not the five Step 3 verification areas, repaired-state authorization,
shared installation/replay interfaces or either V1 execution engine.

Current Step 3 work uses revision 9/checker revision 11. It adds bounded interval
DMA geometry, complete scalar command capture, variable-size publication facts,
joint-state shared-resource checks, cross-bank ACT invalidation and additional
annotation challenges. The [five-area record](v1-verification-areas.md) separates
implemented increments from their still-open completion gates.
Selected wait/fence errors now retain their identity and progress across
interrupts and tag discard, with [read-only recovery evidence](v1-recovery-evidence.md).
Bounded discard histories also retain other terminal requests' effects, including
unreported errors. Uncertain readiness preserves both switch-owner alternatives.
The [versioned content identity](v1-execution-binding.md) is implemented; complete
canonical resume contracts and persisted digest validation are implemented.
Checked recovery/discard permissions and concrete whole-deployment resume
matching are implemented. Host retries are checked production transitions with
one explicit fetch cycle. Engine capture adapters and executable image approval remain open.

## Memory and deployment policies completed

A/C completion is recorded by the [source-bound acceptance gate](../reports/v1-step3-ac-gate.json).
The unified production state and independent checker now cover physical remote
leases, checked mailbox handoffs, cache progress/freshness and inactive staging,
including two-core interrupts and an eight-context deployment. Large proofs use
explicit budgets and all unsupported obligations reject. Immutable image approval and shared installation/replay interfaces remain before
either V1 engine. The [B/E gate](../reports/v1-step3-be-gate.json) closes the five
Step 3 policies; its [obligation matrix](v1-be-completion.md) records proof limits.

Step 4 adds inspected core/image deployments, immutable approval objects and
jointly bound contracts. See [its matrix](v1-approval-design.md) and historical
[checkpoint](../reports/v1-step4-gate.json). The
[final verifier gate](v1-final-acceptance.md) completes public static approval
with 163 active opcodes, all 1,465 obligations, and model and checker revision 15.
The [Phase 1 checkpoint](../reports/v1-phase1-checkpoint.json) covers verified
production, installation and replay. [Functional execution](v1-functional.md) passed the Phase 2 gate.
