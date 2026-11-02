# Fault handling increment

The v0.2 baseline is committed on main. Existing configured Git author identity is retained. Build artifacts stay ignored. Source archives explicitly exclude .git.

Planned commits:
1. Specify fault record, quiet handler entry, context preservation and restart contract.
2. Implement drain, handler dispatch and restart in both software engines; add differential tests.
3. Implement corresponding fetched-core trap control and a restart interface.
4. Add cross-model exception regressions, run acceptance/lint/synthesis, refresh documentation and reports.

Each milestone is committed after its relevant checks. Full ISA, interrupts and OS integration remain outside this scalar increment.

Completed host-serviced scalar milestones: saved record/contract, independent software drain/retry, RTL repair/resume, and five cross-model load/multiply scenarios. Software regressions also preserve async tags and open speculative epochs, finish an older commit, reject replacement code and permit retraps. ISA-dispatched handlers and interrupts remain future work. Final validation and report refresh follow in their own commit.

Validation completed: all ten acceptance stages, 49 Rust tests (including eight fault tests and five cross-model RTL restart scenarios), existing frontend/RTL regressions, strict lint and full-capacity coarse synthesis. Rebuild older executables for semantics revision 3.

## LLVM/backend increment

Next tested commits: (1) typed LLVM target/emitter and build tooling, (2) scalar local-memory frames/spills and PHI lowering, (3) frontend/runtime integration with positive and rejection tests, (4) software/RTL differential validation and evidence refresh. LLVM headers are extracted under ignored build/deps; system packages and Git remotes are unchanged.

LLVM increment: registered typed TargetMachine, frame/spill/local-memory lowering, frontend CLI, runtime arena/memory helpers and independent/RTL tests implemented. General calls and native upstream LLVM/Clang/Rust integration remain future work. System packages were not modified; SDK headers are private build dependencies.

LLVM milestone validated: thirteen acceptance stages passed; 76 typed compiler oracle comparisons, 13 rejection cases and eleven typed programs on fetched RTL. Conservative spilling is correct but slow. Full call ABI, MachineInstr/MC and native frontend/core support remain the next backend steps. Source archive excludes private SDK and Git internals.

## Block-local allocator increment

Implement conservative r32..r59 intervals, retaining spill fallback for CFG/PHI values and pressure. Keep standalone --spill-all baseline; validate distinct outputs in both evaluators, targeted interval/loop/pressure cases, then fetched RTL and the full acceptance suite. Commit implementation and evidence separately.

Allocator implemented and tested against the spill-all strategy: 84 oracle comparisons, reduced frame/traffic on all measured fixtures, plus distinct-pressure/self-loop cases on fetched RTL. Final acceptance and evidence refresh follow.

All fourteen acceptance stages passed for v0.5, including 84 allocator comparisons and thirteen typed programs on fetched RTL. Fixed-input arithmetic cycles 46→34 and memory kernel 1942→1626; full measurements are packaged. No hardware changed. General call ABI/global allocation remain next.

## Direct call ABI increment

Implement opt-in compile-calls using explicit branches and a legal-continuation dispatcher. Preserve caller live values via spills, allocate checked per-call frames, initialize globals once, and isolate heap from the dynamic stack. Validate nested calls, recursion/overflow, pointer arguments and caller-live values in both evaluators and fetched RTL. Preserve legacy force-inlining mode. Commit contract, implementation and validation milestones separately.

Direct-call implementation and targeted tests pass: 48 oracle comparisons, three rejections, nine fetched-RTL call programs, model/RTL overflow-state equality and host retry inside a callee. Native call opcodes and call-nesting certification remain outside this software ABI. Final full-suite validation and report refresh follow.

Final direct-call coverage includes void/narrow/pointer returns, zero/eight arguments, nested/mutual recursion and live caller data: 50 oracle comparisons, three rejections, ten fetched-RTL successes, plus software/RTL overflow equality and host retry tests.

Final v0.6 validation: all sixteen stages passed; 51 Rust tests, 50 direct-call comparisons, three rejection cases and ten fetched-RTL call programs. Both stack overflow and repaired callee return chains match RTL and independent software state. Native call ISA/linkage and indirect calls remain unfinished.

## Prepared-control hardware gate

Implemented independent synchronous preparation reads in all sixteen instruction banks, eight complete target-bundle entries, fixed four-cycle visibility, stale-response cancellation and a pre-invalidation handoff latch. A read-only control dump exposes tokens, normalized ages/payloads and accepted next-fetch counters; startup and host retry fetches are excluded from these counters consistently in both models and RTL. The existing host-fed engine remains unchanged.

Thirty-one three-engine programs compare all scalar/branch registers, complete reduced local memory, issue timing, target payloads and request counters. Three additional fault cases compare bundle cancellation, pending preparation aging during drain, host time exclusion and repaired retry. Existing fetched-core cases and Rust tests pass; coarse synthesis confirms two synchronous instruction read ports per bank, no latches and no structural check failures. Native regression is rerun sequentially because its image files are shared with Rust RTL tests. Counted loops and compiler integration remain pending; compiler defaults are unchanged.

## Counted state and banked instruction buffer

Added the LC instruction subset, independent counter readiness/writeback tracking, strict encoding/relocation handling and STRATA03 loading. Both evaluators implement independent tagged loop-buffer transitions. The fetched core has sixteen eight-word banks with full PC tags, pre-fill next-bundle capture and miss fallback through synchronous instruction SRAM. Fault-boundary LC repair does not create preparation tokens. Debug dumps include LC and all buffer tags/data. Request counters now include actual startup/retry SRAM fetches as well as accepted next-bundle misses.

Thirty-one counted programs compare both evaluators and RTL; four additional cases use full capacities and complete 512 KiB memory comparisons. Six fault cases cover cancelled preparation/counter/back-edge bundles, pending drain, stopped host clocks and scalar/counter repair/retry. Five counter Rust tests, the complete existing Rust suite, prepared regressions and strict lint pass. Synthesis reports 4096 payload bits, 4096 tag bits and 128 validity bits for the loop buffer, two synchronous instruction reads per bank, no latches and no structural errors. Compiler recognition, automatic LC preservation and final default enablement are still being developed locally.

## Compiler control-flow gate (explicit rollout)

The backend now normalizes loops with LLVM LoopSimplify/rotation/LCSSA, proves eligible induction/trip counts with LoopInfo/ScalarEvolution, stages exit PHIs before header updates and saves active LC in checked frames across child loops and calls. Allocation includes emitted trip-count uses, including cross-block uses that must spill under block-local allocation. Private label/bundle records support effect-preserving, within-block preparation placement after allocation. Both the standalone backend and typed driver independently verify final executable bytes and can reload original IR for a baseline fallback.

All 28 acceptance stages passed with the feature explicitly selected: 768 four-mode/three-allocator oracle comparisons, 36 compiled fetched-RTL positives and six callee-fault repair cases, alongside all historical baselines and both lints. Baselines now explicitly request v0.10 control lowering. Measured block-local C memory cycles improve 1625→1334, while PHI cycles regress 637→667 and the pressure case 3834→5212; the reports retain those regressions. A separate default-activation gate follows.

## Default activation and final release gate

Enabled all control optimizations by default after the explicit-mode gate. All 29 stages now pass at v0.11, including 83 Rust tests, 912 control oracle comparisons, 42 compiled RTL positives, six callee-fault variants and 26 default/explicit/baseline comparisons. Added borrowed-object/mutual-recursion coverage and independent recursive-global side-effect checks. Native calls remain opt-in, block-local remains the allocator default, and the legacy compiler is unchanged. Canonical profile fields explicitly record prepared/unprepared timing and dual instruction read paths. Final synthesis, archive verification and GitHub synchronization complete delivery.

Refreshed synthesis passes for both RTL profiles. The fetched core preserves two synchronous reads per instruction bank, explicit target/loop storage, zero latches and zero unresolved structural checks. Warm restarts additionally inspect cleared LC, branch registers, preparation validity and every loop valid bit before exact repeat execution. The source packer checks every archived source against its current SHA-256, and includes current reports.

## Next compiler milestone: exit-PHI traffic

Use the measured v0.11 regressions to split final loop exits from counted back-edges. Retain staged lowering for diagnosis and loops without exit PHIs. Start opt-in; require all allocator/result/memory/RTL comparisons and the full suite before enabling the new default. The contract is in docs/loop-exits.md; no ISA, timing or RTL change is planned.

The split lowering passed the full 31-stage suite while opt-in: 1,968 staged/split oracle checks, 90 compiled RTL positives, 12 callee repair variants and 15 option rejections. Baseline/prepared-only and no-exit-PHI binaries remain identical; all allocator strategies reduce designated cycles/traffic with unchanged frame sizes. Division/remainder loops exercise the reserved latch scratch register. Default activation follows this completed gate.

Enabled split exits by default after the opt-in 31-stage gate, preserving staged diagnostics and no-exit-PHI bytes. Default command checks compare explicit split output against implicit defaults for typed commands. The final validation repeats the full suite at v0.12; hardware and ISA/profile hashes remain unchanged.

Final v0.12 validation passed all 31 stages and 83 Rust tests, including 1,968 paired oracle checks, 90 compiled RTL positives, 12 callee-fault repair variants and 15 malformed-option rejections. Block-local PHI cycles improve 667→543 and pressure 5212→4248 versus v0.11 staged lowering, with less local traffic and identical frames. Pressure remains slower than the original non-counted baseline and is reported explicitly. Both RTL lints pass; unchanged hardware retains its existing synthesis evidence. Archive/source checksums and publication complete delivery.

## Architecture foundation reset — specification 1.0

At the user's request, paused optional compiler/RTL expansion and reread all39
pages of the original PDF, including visual checks of encoding,cache and dot
example pages. Source SHA-256 is pinned in the new specification. Earlier scalar
milestones were subset gates, not completion of the original architecture gate.

Completed docs/spec as the normative `strata64-v1` design baseline, with a shorter
review summary,40 retained/clarified/changed decisions and full source-section
coverage. Added isa/v1 with163 opcode entries,52 operand formats and an explicitly
unimplemented full reference profile. Definitions cover all PDF instruction
families,FP/vector/crypto numerical details,rotation,resources,memory/DMA/cache/
speculation,mailboxes,threading,privilege/traps,ABI and verified code installation.

Cross-feature review supplied compact scaled post increments and independent
latency1 base/latency3 load writebacks; counted nine scalar,five vector and three
branch writeback paths plus dedicated per-context wait completion. Clarified
suspended wait deadlines,poisoned predicate reductions and irreversible external
errors. Full16-cycle commit/drain and explicit multi-pumped service capacity
replace the PDF's unsupported six-cycle bound. The PDF's N+22 microkernel passes
a heterogeneous signed-lane/physical-readiness audit,but full ABI RRB restoration,
zero-trip guards and vector tails add their actual costs.

STRATA04 and full-spec hashes are a separate compatibility namespace. Six exact
normative documents are bound into the catalog identity; changed prose cannot
silently retain a stale semantics fingerprint. Legacy scalar source/profiles,
RTL,compiler defaults and binary compatibility are unchanged.

Validation: make check-spec and explicit source-PDF hash check pass (163 entries,
52 formats,both published words,signed immediate boundaries,five rejection
mutations,11 heterogeneous dot trip counts,document links and normative hashes).
All83 existing Rust integration tests pass,including their fetched-RTL fault
checks. Existing generated scalar constants remain current; Python compilation
and git diff whitespace checks pass. No RTL changed; the prior full31-stage and
synthesis reports remain historical evidence,not rerun full-v1 conformance.
Future make check runs the new spec gate before existing stages. Source packaging
now requires the spec check and includes the specification,catalog and report.

Next implementation is the new identity plus paired reference-model/verifier
expansion,following docs/spec/conformance.md. The full platform,full-spec binary
freeze and physical FPGA gate remain incomplete. Documentation baseline completion
does not turn the current scalar implementation into a full ISA implementation.

## Full V1 reference-engine implementation — shared foundation

Started the approved four-phase plan in order,with independent engine execution
logic retained as a requirement. Phase1 remains in progress;neither new engine
is started. The durable phase/checkpoint record is docs/reference-v1-progress.md.

Focused commits resolve documented architecture errata,then add full V1 typed
codec/effects,bounded canonical metadata/SHA-256,validated profiles,binary-derived
control sets,physical-register timing/deployment inputs,and STRATA04 inspection.
V1 architecture hashes include the implementation errata;legacy scalar hashes
and defaults remain unchanged. The codec covers163 entries/52 formats and all
legal type/mode classes. Timing uses physical mappings and independent readiness
for post base/data. Predicate facts are derived through actual writes/rotation,
including adversarial alternative writers and poison;even/odd numbering alone
is never authority. Structural/timing passes and proof parsers explicitly do
not create runnable approval. The inspector validates complete return bitmap
hashes but retains resume/overlay claims for later proof/installation.

Opt-in asm-v1/dis-v1/machine-v1/inspect-v1 commands support lossless field fixtures
and inspection without enabling V1 run/verify. CLI tests confirm the distinction
and preserve outputs after invalid input. Field syntax/limits and all remaining
work are documented in docs/reference-v1-foundation.md.

Full validation passed all33 acceptance stages and132 Rust tests (49 new V1 and
83 legacy),including both RTL lints and all existing compiler/runtime/RTL tests.
Foundation evidence includes535 positive codec samples,20,000 decoder inputs,
16,000 metadata inputs,5,000 deployment/proof inputs each,4,000 ELF mutations
and every truncation of a valid fixture. RTL is unchanged;no new synthesis or
physical hardware claim is made. Reports distinguish foundation checks from
unimplemented full-model conformance. Archive/source checksum verification follows.

The next required implementation is full memory/lease/speculation proof checking
and whole-deployment resource analysis,then resume contracts and verified image
installation/state interfaces. Complete that Phase1 gate before functional or
cycle/event execution work. The four-phase plan is not complete.

Final loader hardening adds total materialization and complete bitmap allocation
limits,with two malicious-capacity regressions. The final33-stage suite passes after
those source/binding changes,with132 Rust tests (49 V1).


## Scoped closure: inconsistencies and decoder/ISA representations

Audited the two requested Phase1 sections against E-001–E-006,the normative
instruction/machine rules,catalog,generated tables and typed operand effects.
They were nearly complete. Corrected one representation omission: br.reg now
explicitly reads its own preparation resource; native calls/returns read the
pre-issue entry set,with b0 invalidation remaining separate. Catalog call/return
read lists now agree. No opcode/operand encoding,legacy behavior,compiler or RTL
changes. V1 catalog identity updates deliberately;regenerate V1 artifacts.

One focused regression is added. All133 Rust tests,strict Clippy and spec/table
checks pass. The existing33-stage full regression is retained as prior evidence;
it is not misreported as rerun for this small follow-up. Section closure and
scope are recorded in reports/v1-section-closure.json. These two sections are
complete;the full verifier/shared interfaces and overall Phase1 gate remain open.
