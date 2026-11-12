# Implementation status — version 0.12

**The complete platform remains unfinished.** The scalar foundation includes independent evaluators, fetched RTL, checked calls, canonical code objects and separate C/Rust/IR translation units. No full-ISA or FPGA-board completion gate is claimed.

| Planned subsystem | Implemented and tested | Remaining before the full gate |
|---|---|---|
| Architecture contract | Complete normative [v1 design baseline](docs/spec/README.md),163 opcode entries,52 formats,FP/vector numerics,privilege/traps,rotation,threads,DMA/cache/atomics,staging and full bare-metal ABI; legacy scalar contract retained | Implementation conformance and eventual binary freeze; full-reference profile is explicitly unimplemented |
| Software reference | Independent Rust interpreter and cycle/event model covering all 57 enabled scalar instructions; cross-checks of values, branch/counter state, tagged instruction buffers, local bytes, exact issue timing, waits, faults and ACT/SSB behavior | Vector/FP and other instruction families, full memory hierarchy/DMA/cache, thread/core models, ISA-dispatched traps and interrupts |
| Assembler/container | Labels/bundles/extensions, disassembly, canonical ELF64 code objects with scoped/exported symbols and branch/check/call/Prep40 relocations, verified linking/maps, canonical STRATA01/02/03 metadata and target-bound images | Data/pointer relocations, archives/general linker/debugger, arbitrary indirect calls, staged executable regions and physical host loader transport |
| Verifier | Existing scalar verification retained; V1 adds independently checked range/physical-provenance facts, supported annotation proofs, a production unified lifecycle/deployment state with independent checking, DMA/cache/store lifetime checks and independent oracles | Immutable multi-image approval and the final system acceptance gate; V1 approval gate remains closed |
| Compiler | LLVM TargetMachine prototype; typed scalar local memory/globals/PHIs; three allocation strategies; opt-in native/dispatch calls with checked frames and recursion; default prepared/counted lowering with nested/call LC preservation; checked C/Rust/IR linkage | Indirect/unresolved/variadic/aggregate/EH calls, rotating allocation, MachineInstr/MC objects, native frontend/core targets, vectorization/PGO/global memory planning |
| Runtime | One-time globals, isolated checked call stack, native returns and continuation dispatcher, per-loop counter slots, bounded local arena/memory helpers, compiler-emitted scalar div/rem and host trap service | Wider arithmetic helpers, general linkage/standard libraries, instruction-level traps/mailboxes, shared allocation and native Rust target/core |
| RTL | Fetched 2M/2I/1B single-context core, dual-read synchronous instruction banks, eight target buffers, a 128-syllable tagged loop buffer, branch/LC state, two synchronous local load ports, byte stores, multiply-low/high pipelines, predicates/branches/nops, precise fault cancellation, repair/retry and prior-operation drain; previous integer issue engine retained | Full 8-issue mix, vector/FP/X units, ACT/SSB/async/DMA/data-cache hardware, AXI, ISA-dispatched traps/interrupts, four contexts and two cores |
| FPGA delivery | Full-capacity coarse core synthesis with SRAM/operator counts, synchronous-read/latch/structural checks; earlier engine generic-cell synthesis | FPGA register-file/SRAM port mapping, device selection, technology mapping, clock constraints, place/route, timing closure, board execution |
| Benchmarks | Scalar kernels from C/Rust on software and fetched RTL; memory/speculation/async examples; independent integer oracles and mathematical §14 audit | Encoded vector dot product/matrix multiply, real parsing/crypto/DMA workloads, throughput/power measurements |

## Phase1 section closure

The identified specification inconsistencies (E-001–E-007) and decoder/ISA
representation sections are complete. A small consistency fix explicitly records
preparation-entry reads for register branches and native calls/returns,matching
the normative pre-issue rule. At that scoped closure,133 Rust tests,strict Clippy
and spec/generated checks passed. Current evidence is reported below.
The full verifier and shared execution interfaces remain unfinished; see the
[section-level progress](docs/reference-v1-progress.md#phase1-sections).

## Full reference engine implementation — Phase1 in progress

The requested four-phase implementation is tracked in
[reference-v1-progress.md](docs/reference-v1-progress.md). The shared V1 namespace
now has all163 opcode layouts/52 formats,lossless field tools,typed effects,
bounded canonical metadata,validated profiles,binary-derived control maps,
physical-register timing analysis,deployment/proof input parsing and STRATA04
integrity inspection. The unified checked analysis adds range/congruence,
physical provenance,DMA/cache/store lifetimes and conservative deployment
envelopes,with independent invariant checking and a reduced transition oracle.
Step 2 is complete: one production state, independent invariant checking and
architectural fault behavior, with [source-bound checkpoint evidence](reports/v1-step2-gate.json).
Current Step 3 increments use state-model revision 9/checker revision 11, adding
bounded variable DMA/captured parameters, actual joint-state writeback/lease
checks, cross-bank ACT invalidation, stronger alias/assertion evidence and
retained external-failure/discard history through recovery. Uncertain wait
readiness covers both switch-owner choices; the versioned execution-content
identity avoids circular resume-digest binding. Checked canonical joint-state
contracts, checked recovery/discard permissions and concrete resume matching are
implemented. The matcher checks one whole joint alternative with actual
generations, original deadlines and irreversible effects. Production host retries
include an explicit fetch cycle; engines do not yet capture or enforce V1 state.
Static handler admission now covers all special and fault
dispatches, including speculation checks and loop-state aliases; read-only
policy evidence is derived from the checked graph.
See [the state-model contract](docs/v1-state-model.md) and
[the five-area progress record](docs/v1-verification-areas.md).
These analyses do not grant execution approval.

The current source-bound acceptance report records the Rust test count and all
38 regression stages, strict linting, compiler/runtime/RTL comparisons and both
RTL lints. The A/C checkpoint records the completed memory/deployment gate.
The historical Step 2 checkpoint records 203 tests. Current source-bound evidence
is recorded in the acceptance and verifier reports.
Full-verifier approval is still unavailable pending the final verifier gate.
The [qualification audit](docs/v1-final-acceptance.md) covers system behavior,
register effects, ordinary local memory, gather and speculative memory. The
latest increment closes 80 rows, including checked reload, whole-bundle
cancellation and the exact commit boundary. The full gate has 302 rows left.
[Step 4's implementation](docs/v1-approval-design.md) provides joint multi-image
analysis and private immutable approval construction, with source-bound evidence
in the [Step 4 checkpoint](reports/v1-step4-gate.json). Production approval remains
explicitly disabled. All five Step 3 areas are complete at the
verification layer, as recorded by the source-bound B/E gate. The
[B/E checkpoint](reports/v1-step3-be-gate.json) and
[obligation matrix](docs/v1-be-completion.md) document the conservative proof
limits. Historical A/C and D checkpoints retain their original source bindings. V1
`verify-v1` returns a closed-gate diagnostic even when the complete supported joint analysis passes.
Phase 1 also retains its separate linking/installation/replay interfaces gate.
Neither V1 engine is started; the two existing scalar engines retain their
57-instruction behavior. See [verifier scope](docs/v1-verifier.md),
[verifier evidence](reports/v1-verifier-progress.json) and
[foundation report](reports/v1-foundation-report.json).

## Architecture foundation completed (specification 1.0)

Reread the39-page PDF and documented40 retained/clarified/changed decisions,
including the16-cycle commit/drain bound,core-cycle timing,compact post-increment
and full writeback/service costs. The [review summary](docs/spec/summary.md)
explains the major choices. The full specification has its own `strata64-v1`
identity and proposed STRATA04 container; existing code and scheduled binaries
are unchanged. Specification checks do not constitute full executable conformance.
Optional compiler expansion is paused; subsequent work follows the foundation
and paired model/verifier gates in [conformance.md](docs/spec/conformance.md).

## Loop exit lowering completed (0.12)

The split final-exit path avoids repeated exit-PHI capture and final header
updates. The final 31-stage suite passes, with 83 Rust tests, 1,968 staged/split
oracle checks, 90 compiled RTL positives, 12 callee repairs and 15 option rejections. Both strategies remain selectable, with split the typed/backend default.
Tests compare every allocator, zero/one/many trips, PHI cycles, pressure, nested
and recursive calls, borrowed objects and division/remainder scratch use.
Baseline/prepared-only and no-exit-PHI binaries remain unchanged; frames do not
grow. The ISA, machine profiles and RTL remain unchanged. Measured results,
including remaining regressions against the non-counted baseline, are in
[loop-exits-summary.md](reports/loop-exits-summary.md).

## Control-flow gates completed (0.11)

Prepared transfers, counted-loop buffering/preservation and compiler integration
pass both independent evaluators, fetched RTL and the full regression gate.
`all` is the typed/backend default; native calls remain opt-in and allocation
remains block-local. The legacy text compiler is unchanged. The final suite has 29 stages and 83 Rust tests. Four-mode checks cover 912 oracle comparisons, 42 compiled RTL positives and six compiled callee repairs. Measurements and fallbacks are recorded in the current reports; see
[control-flow compilation](docs/control-flow.md).

The new suite compares all scalar/branch registers, LC, normalized preparation
state, every tagged loop word, complete local memory/stack and exact issue traces.
It covers nested and mutual recursion, borrowed caller objects, PHI cycles,
pressure, cold/conflicting/large buffers, host repair, timing boundaries and legal
return rejection even when an illegal destination has been prepared.
Independent final-byte verification also covers standalone output and baseline
re-emission after capacity/scheduling failures. The synthesis report validates
both synchronous instruction ports and explicit buffer storage. Frequency, fit,
power and physical FPGA execution remain unmeasured.

## Earlier validation milestones

The notes below preserve the history of prior releases. The feature table above
and current reports describe the current implementation.

## Newly validated behavior (historical)

- Independent interpreter tests cover all enabled opcodes, random arithmetic/memory sequences, ACT eviction, 16 async tags, byte forwarding, poison, commit visibility, timed waits and faulting-bundle cancellation.
- Buffered stores now invalidate pre-existing ACT records immediately upon buffering. Without this fix, `ld.c` could incorrectly retain a stale value despite store-buffer forwarding. The software profile semantics revision is now 3 and old compatibility fingerprints are invalidated.
- The old functional mode that drained every bundle has been removed. `run --functional` and `interpret` use the independent evaluator and preserve observable commit/wait timing.
- Fetched RTL tests compare all 64 registers, all test local-store bytes, exact issue PCs/cycles and total cycles. They exercise every bank alignment, mixed multiply latencies, simultaneous M/I operations and C/Rust frontend output.
- A full-size RTL test fills all 32768 code syllables and accesses the last word of the default 512 KiB local store, in addition to reduced-capacity differential tests.
- Separate RTL fault tests check whole-bundle cancellation and prior-pipeline draining. Host-serviced load/multiply trap and retry states now agree across the two software engines and RTL. Instruction-level handler dispatch and interrupts remain unfinished.
- Distinct default and test core profiles prevent reduced RAM capacities from being presented as the reference hardware configuration. ELF loading rejects unsupported instructions, wrong descriptor hashes and excess code capacity.

## Next implementation gates

1. Use the completed v1 architecture baseline as the foundation; implement its explicit architecture identity and reconcile scalar semantic differences before adding dependent features.
2. Finish the V1 verifier and shared Phase 1 interfaces first; then implement the independent functional engine, followed by the cycle/event engine and full conformance, in that order.
3. Migrate the typed LLVM prototype toward MachineInstr/MC and native frontend/core-library targets; retain native/control/allocation conformance.
4. Add X/F/vector and speculative/async/DMA/data-cache hardware to the fetched scalar core, with differential tests for each feature.
5. Add compiler memory planning/PGO/modulo scheduling, timed four-context execution and multicore integration.
6. Map register/SRAM ports and arithmetic to a selected FPGA, measure device resources, close timing and test the physical board.

Coarse SRAM/operator counts, generic gate counts and FPGA LUT/DSP counts are different measurements. Neither synthesis report establishes clock frequency, FPGA fit, power or physical execution. Reports are in `reports/`; reproducible commands are in README.md.

## Fault increment completed

Git was initialized before implementation; the baseline and each tested milestone are separate commits. The four requested tasks are implemented for a host-serviced scalar trap boundary: saved PC/cause/context, drain/service/retry in both software evaluators, matching RTL repair/resume ports, and cross-model regressions. This does not provide an encoded handler-entry/return ISA or interrupts. Outstanding async tags and speculative stores are preserved in software; their RTL units remain unimplemented.


## Typed backend increment

Version 0.4 adds a registered LLVM 22 C++ TargetMachine with a custom typed-IR emission pass and the `compile-llvm` command. It is an initial backend, not the completed LLVM target originally planned. Direct calls inline; general calls, recursion, dynamic stack frames, stock llc integration and MC object output remain unfinished. The initial v0.4 implementation spilled all SSA values; v0.5 adds block-local register homes. Header-only local arena/memory runtime support is implemented and checked against the final emitted layout. New LLVM development dependencies remain private/ignored and are not packaged.

Validation adds 76 independent comparisons, 13 rejection cases and eleven fetched-RTL programs for the typed compiler/runtime path, in addition to the existing suite. No hardware/ISA changes or new physical FPGA claims were made in this increment.


## Block-local allocation increment

Version 0.5 assigns r32..r59 to same-block SSA intervals and safely reuses homes after last use. Arguments, PHIs/back-edges, cross-block uses and pressure overflow retain frame slots. The spill-all baseline remains selectable in the standalone driver. Validation adds 84 independent comparisons across both allocation strategies and both evaluators, seeded arithmetic graphs, distinct 80-load pressure and self-loop PHIs. Thirteen typed programs now execute on fetched RTL. Measurements are per-input simulator results, not broad performance or FPGA clock claims. General calls and global/rotating allocation remain unfinished.


## Direct-call ABI increment

Version 0.6 adds opt-in `compile-calls`: multiple emitted functions, explicit continuation returns, caller-clobber-aware local allocation, per-call stack frames, narrow/pointer/void results, up to eight scalar arguments, and bounded direct/mutual recursion. Heap and stack are disjoint, globals initialize only at boot, and a fault inside a callee can resume through the saved return chain. Validation adds 50 result-oracle comparisons, three call rejection cases, ten fetched-RTL programs and two Rust context/overflow tests. Full native-call instruction support, object linkage and call-nesting proof remain future work; this is an explicit-branch software ABI.


## Linkage increment (0.7)

- Canonical code-only ELF64 ET_REL objects carry local/global symbols, branch18
  and check12 RELA relocations and exact ISA/profile fingerprints. The linker
  preserves whole bundles, resolves strong imports/exports, optionally inserts an
  entry branch, emits a map and verifies the complete relocated binary. Existing
  assembly-source concatenation remains available.
- `compile-units` separately invokes C/Rust compatibility frontends, checks each
  input's layout and external symbol signature before LLVM linkage, then emits
  one scheduled whole-program object/executable. Cross-language calls, shared
  globals, internal-name collisions and cross-unit mutual recursion are tested.
  Native independently generated machine-code functions still need the planned
  call/return ABI and MC integration; no such completion is claimed.
- Ten Rust linkage tests cover object round trips, extension/bundle-relative
  relocation, range boundaries, cross-object timing/resources, malformed metadata
  and 2,000 seeded object mutations. CLI tests add 51 result comparisons over
  shuffled branch graphs and nine rejection cases. Separate-unit tests add 58
  comparisons and sixteen rejection cases, including preserved prior outputs.
- Twelve linked programs match fetched RTL on all 64 registers, all 1 KiB of
  local memory including call frames, issue PC/cycles and total cycles. RTL logic
  is unchanged; the existing coarse synthesis evidence applies to that logic.

Next work remains the full ISA supplement and feature expansion, native call/
return metadata, global allocation/MachineInstr/MC, executable staging, full
memory hardware, threading/multicore and device-specific FPGA implementation.


## Arithmetic increment (0.8)

The typed backend now lowers scalar unsigned/signed division and remainder to
existing instructions, with fixed per-width iterations, truncation toward zero
and dividend-signed remainders. Generated checks use the existing data-fault
boundary for zero divisors and signed quotient overflow. No ISA/profile encoding
or RTL divider was added. The legacy text bridge remains unchanged.

760 independent result comparisons, ten CLI fault executions and eighteen
fetched-RTL programs cover supported widths, all sign combinations, high-bit
unsigned divisors, narrow/minimum values, C/Rust and register/spill preservation.
A Rust regression additionally compares saved PC/cause/issue/drain cycles, every
register and all test local memory across both evaluators and RTL in five emitted
arithmetic-fault cases. This brings the full suite to 21 acceptance stages and 62
Rust integration tests. Native LLVM/MC, native calls, vector/FP and the remaining
platform gates are still unfinished.


## Native call milestone (0.9)

Native bget/bset/br.call/br.ret, branch readiness/writeback accounting, quiet
entries, conservative return CFGs, exact-byte control metadata, Call18 objects,
versioned native ELF and full bitmap images work across software and fetched RTL.
compile-native and compile-units --native-calls opt in; dispatch calls and the
block-local default remain unchanged. Metadata derives from bytes, never grants
unchecked targets. Runtime rejects illegal continuations; nesting integrity and
protection against substituting another legal continuation remain outside scope.

All 22 acceptance stages pass, with 71 Rust integration tests. Sixty native versus
dispatch oracle comparisons and fifteen native RTL programs cover calls, frames,
recursion, cross-language units, arrays and arithmetic. The Rust full-profile
case compares all 512 KiB, and reduced cases compare all 1 KiB including stacks.
Five native fault scenarios compare saved/final context and retry across both
engines and RTL. Coarse synthesis confirms the unchanged code/local capacities,
synchronous read inference, the new 4 KiB asynchronous return bitmap, 512-bit
branch bank and no latches/structural errors. Physical FPGA mapping is unfinished.

The following milestone adds opt-in whole-function allocation. MachineInstr/MC, independent
native function objects, the full ISA/memory hierarchy and
threads/multicore remain later milestones.


## Whole-function allocation milestone (0.10)

The opt-in global strategy computes edge-aware SSA liveness and deterministic
interference coloring, including arguments and PHIs, in r32..r59. Values live
across actual calls and pressure overflow spill; PHI transfers retain complete
capture-before-write staging. Spill-all/block-local remain selectable and the
existing defaults are unchanged. This is still a typed-IR TargetMachine prototype,
not MachineInstr/MC, a coalescing/rotating allocator or independently emitted
native compiler function objects.

318 independent oracle comparisons cover 21 fixtures with three strategies and
two engines, including diamonds, joins, irreducible CFGs, PHI cycles/self edges,
nested loops, call-live/loop spills, dead values, pressure, division and eight
seeded CFGs. Repeated global compilations produce identical assembly/executable
bytes. Sixty-six strategy/fixture executions match fetched RTL, including mixed
C/Rust units, every scalar/branch register, all local memory/stack and exact timing.
Three pressure runs compare the full 512 KiB; other cases compare complete 1 KiB.
Native fault tests additionally run both block-local/global lowering strategies.
All 24 acceptance stages and 71 Rust integration tests pass.

The original full-platform completion gates remain unmet. Native call target/
timing safety does not prove exact call nesting. Native frontend targets, LLVM
MachineInstr/MC, general object data/linkage, vector/FP, full
memory hardware, executable staging, threads/multicore and physical FPGA work
remain. No protected call stack, hardware authentication, board fit or clock
frequency is claimed.

## Final verifier audit in progress

The [audit record](docs/v1-final-acceptance.md) and
[current measured matrix](reports/v1-final-audit-progress.json) supersede old
source counts while retaining the historical gates above. All 163 opcodes have
active-issue fixtures across 535 candidates. The system audit covers 26 system
obligations and 15 dynamic checks with source-bound evidence. Model 11 adds
overlap cancellation and requires regenerating persisted resume claims. The register audit covers 938 rows across 94 opcodes, including every
typed mode and conversion pair. Memory, resources, control and implicit-effect
rows remain open. Model 12 preserves reduction dependencies and changes resume
claim identities. Production approval and Phase 1 remain closed. The suite has 38 resumable
stages.
