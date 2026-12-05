# Implementation status — version 0.12

**The complete platform remains unfinished.** The scalar foundation includes independent evaluators, fetched RTL, checked calls, canonical code objects and separate C/Rust/IR translation units. No full-ISA or FPGA-board completion gate is claimed.

| Planned subsystem | Implemented and tested | Remaining before the full gate |
|---|---|---|
| Architecture contract | Complete normative [v1 design baseline](docs/spec/README.md),163 opcode entries,52 formats,FP/vector numerics,privilege/traps,rotation,threads,DMA/cache/atomics,staging and full bare-metal ABI; legacy scalar contract retained | Eventual binary freeze |
| Software reference | Independent V1 functional and cycle engines covering 163 opcodes. [Phase 4 reference conformance](docs/v1-reference-conformance.md) passed all 45 reference obligations, including recovery, capacity, live replay, workloads and both binary32 sweeps. | Continue testing new compiler workloads against both engines. |
| Assembler/container | Canonical ELF64 code objects and STRATA04 executable production, verified linking, target-bound images, and tested software installation and staging. | Broader object and debugger support, arbitrary indirect calls, and physical host loader transport. |
| Verifier | Complete static V1 verifier with independent checking, joint multi-image analysis and immutable public approval. The V1 engines enforce the runtime checks and concrete resume contracts. | Integrate verifier-approved loading and runtime checks as hardware coverage grows. |
| Compiler | Verified STRATA04 C and Rust `no_std` compilation through LLVM MachineInstr and MC, with opt-in native Clang and rustc targets. Scalar and eight-lane binary32 lowering, native calls with stack-passed scalar arguments, checked frames, prepared transfers, counted loops and opt-in affine DMA tiling. | Wider call and runtime support, rotating allocation, broader vectorization, larger tiled kernels, PGO and global memory planning. |
| Runtime | One-time globals, isolated checked call stack, native returns and continuation dispatcher, per-loop counter slots, bounded local arena/memory helpers, compiler-emitted scalar div/rem and host trap service | Wider arithmetic helpers, general linkage/standard libraries, instruction-level traps/mailboxes, shared allocation and native Rust runtime libraries |
| RTL | [Two-tag inbound DMA](docs/v1-inbound-dma-staging.md), [tagged global memory and waits](docs/v1-fetched-async.md), [checked quiet supervisor return](docs/v1-fetched-eret.md), [supervisor repair window](docs/v1-fetched-repair.md), [verified supervisor dispatch](docs/v1-fetched-handler.md), [synchronous trap records](docs/v1-fetched-trap-record.md), [alias validation and checked reloads](docs/v1-fetched-act.md), [speculative-load and poison propagation](docs/v1-fetched-poison.md), [speculative store epoch and fixed commit](docs/v1-fetched-store-buffer.md), [rotating loop control and mapped writebacks](docs/v1-fetched-rotating.md), [base integer and ordinary local memory](docs/v1-fetched-base.md) with all four comparison modes and dual gathers, [complete F and X classes](docs/v1-fetched-full-f.md), [fetched IEEE arithmetic profile](docs/v1-fetched-ieee.md), [eight-slot typed-vector profile](docs/v1-fetched-typed-vectors.md), [complete fetched V1 X class](docs/v1-fetched-x.md), [fetched V1 crypto profile](docs/v1-fetched-crypto.md) with CRC32C and dual-block AES, [fetched V1 vector profile](docs/v1-fetched-vector.md) with aligned vector memory and binary32 F issue, [fetched V1 scalar profile](docs/v1-fetched-scalar.md) and legacy 2M/2I/1B single-context core, dual-read synchronous instruction banks, eight target buffers, a 128-syllable tagged loop buffer, branch/LC state, two synchronous local load ports, byte stores, multiply-low/high pipelines, predicates/branches/nops, precise fault cancellation, repair/retry and prior-operation drain; previous integer issue engine retained | Remote-local DMA and ownership handoff, live-resource supervisor return, AXI, interrupts, four contexts and two cores |
| FPGA delivery | Full-capacity coarse core synthesis with SRAM/operator counts, synchronous-read/latch/structural checks; earlier engine generic-cell synthesis | FPGA register-file/SRAM port mapping, device selection, technology mapping, clock constraints, place/route, timing closure, board execution |
| Benchmarks | Scalar kernels on fetched RTL. C and Rust V1 dot product, explicit and automatically tiled matrix multiply, LEB128, CRC/AES, DMA and pointer chasing in both reference engines. | Larger workloads, FPGA throughput and power measurements. |

## Phase1 section closure

The identified specification inconsistencies (E-001–E-007) and decoder/ISA
representation sections are complete. A small consistency fix explicitly records
preparation-entry reads for register branches and native calls/returns,matching
the normative pre-issue rule. At that scoped closure,133 Rust tests,strict Clippy
and spec/generated checks passed. Current evidence is reported below.
The static verifier and [shared Phase 1 interfaces](docs/v1-installation.md) are
complete at the contract and controlled-backend level.

## Full reference engine implementation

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
Step 3 introduced
bounded variable DMA/captured parameters, actual joint-state writeback/lease
checks, cross-bank ACT invalidation, stronger alias/assertion evidence and
retained external-failure/discard history through recovery. Uncertain wait
readiness covers both switch-owner choices; the versioned execution-content
identity avoids circular resume-digest binding. Checked canonical joint-state
contracts, checked recovery/discard permissions and concrete resume matching are
implemented. The matcher checks one whole joint alternative with actual
generations, original deadlines and irreversible effects. Production host retries
include an explicit fetch cycle. The V1 engines now capture concrete state and enforce the checked resume interface.
Static handler admission now covers all special and fault
dispatches, including speculation checks and loop-state aliases; read-only
policy evidence is derived from the checked graph.
See [the state-model contract](docs/v1-state-model.md) and
[the five-area progress record](docs/v1-verification-areas.md).
The public verifier binds static approval to these checked facts.

The current source-bound acceptance report records the Rust test count and all
38 regression stages, strict linting, compiler/runtime/RTL comparisons and both
RTL lints. The A/C checkpoint records the completed memory/deployment gate.
The historical Step 2 checkpoint records 203 tests. Current source-bound evidence
is recorded in the acceptance and verifier reports.
All five Step 3 areas are complete at the verification layer. The
[B/E checkpoint](reports/v1-step3-be-gate.json) and
[obligation matrix](docs/v1-be-completion.md) document the conservative proof
limits. The [Step 4 implementation](docs/v1-approval-design.md) adds joint
multi-image approval and binds the checked evidence to exact deployment inputs.
The [final acceptance](docs/v1-final-acceptance.md) closes all 1,465 static
verifier obligations and validates the public approval API and CLI.
The [Phase 1 acceptance](reports/v1-phase1-checkpoint.json) covers STRATA04
production, installation and replay contracts.
The [functional interpreter gate](reports/v1-functional-gate-checkpoint.json)
closes Phase 2 with 535 encoded execution cases and checked cross-feature recovery. The two existing scalar engines retain their 57-instruction
behavior. See [verifier scope](docs/v1-verifier.md),
[verifier evidence](reports/v1-verifier-progress.json) and
[foundation report](reports/v1-foundation-report.json).

## Architecture foundation completed (specification 1.0)

Reread the39-page PDF and documented40 retained/clarified/changed decisions,
including the16-cycle commit/drain bound,core-cycle timing,compact post-increment
and full writeback/service costs. The [review summary](docs/spec/summary.md)
explains the major choices. The full specification has its own `strata64-v1`
identity and proposed STRATA04 container; existing code and scheduled binaries
are unchanged. Specification checks do not constitute full executable conformance.
This historical increment paused optional compiler expansion. Subsequent work followed the foundation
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

The [compiled V1 workloads](docs/backend.md#reference-workloads-from-c-and-rust)
run in both reference engines. The report links the verified images to
independent expected results, fault cases and live-request replay.
The MachineInstr and MC paths share the verified V1 object linker, with
byte parity against the diagnostic assembly path. The default V1 machine
backend also lowers the binary32 dot and explicitly double-buffered DMA
matrix workloads. The fetched V1 scalar, vector and crypto profiles accept
verified V1 syllables and have separate differential and coarse synthesis
evidence. The vector profile covers binary32 add/subtract/multiply/FMA and
aligned local vector memory, including the compiler's binary32 vector paths.
The crypto profile executes compiled C and Rust CRC and AES workloads and
checks X-class writeback alongside M and F results. The full X profile
adds SHA-256 compression and scheduling, both LEB128 forms and their
length helpers, and all remaining bit and byte operations. The typed-vector profile
exercises the full eight-operation issue mix, with integer vectors
and binary32 reductions on both F slots. The IEEE profile also runs
binary64, binary16 and bf16 arithmetic, conversion and reductions, with
exact bf16 dot accumulation. The full F profile adds the three
bit-exact binary32 approximation operations. The base profile additionally
covers all 50 non-special I operations and all 14 ordinary local memory
operations, with separate issue-time checks and five-cycle gather results.
The rotating profile adds physical register mapping across M, I, F, X
and B, loop prologues and epilogues, and the user special-register subset.
The store-buffer profile adds 16-entry epochs, scalar/vector/gather
forwarding, complementary commit and abort, and precise 16-cycle publication.
The poison profile adds ld.s and chk.s with physical poison sidebands
across the issued scalar, vector and X-operation pipelines.
The ACT profile adds 32 insertion-ordered alias records, same-address
checked reloads, and invalidation from local stores and epoch publication.
The trap-record profile adds explicit traps and full-width saved fault
addresses for host service with TVEC zero. The handler profile also
dispatches one verified supervisor region after drain and retains the user
register bank, memory resources and original fault across handler execution.
The repair profile adds the physical saved-state window and checks EPC against
a bitmap of decoded bundle starts. The [checked-return profile](docs/v1-fetched-eret.md)
adds a trusted hardware capture and compatible quiet retry and alternate restart.
The [async profile](docs/v1-fetched-async.md) adds dual tagged global
submission, ordered DRAM and shared reads, stores and atomics, and dedicated
wait publication in Modes F and T.
The [inbound DMA profile](docs/v1-inbound-dma-staging.md) adds `dma.get`,
`dma.get2d` and `dma.wait` on tags `d0` and `d1`, with byte-accurate service
and atomic visibility in Modes F and T. The 2D command accepts positive,
negative and zero source strides with packed local destinations.
[LLVM backend](docs/backend.md)

Opt-in [automatic loop optimization](docs/v1-loop-optimization.md) emits
eight-lane binary32 operations and double-buffered 1D or 2D DMA for bounded
affine matrix loops from ordinary C and Rust. The gate compares optimized,
scalar and serial schedules in both reference engines.

The [outbound DMA profile](docs/v1-outbound-dma.md) adds `dma.put` on both tags,
shared inbound/outbound service, source read leases, and exact confirmed prefixes.

The [list-DMA profile](docs/v1-dma-lists.md) adds `dma.gather` and
`dma.scatter`, including checked leased descriptors, ordered writes to
duplicate destinations, and distinct byte and block progress.

The [global copy profile](docs/v1-dma-copy.md) adds checked `dma.copy`
with exact tag progress and snapshots supplied by the trusted fabric.

The [instruction staging profile](docs/v1-ifetch.md) adds checked `ifetch`,
wait publication receipts, and a fresh-upload guard for host-verified code.

The [staged activation profile](docs/v1-fetched-activation.md) installs a
verified contiguous suffix at a stopped boundary. The trusted loader checks
the consumed receipt and staged bytes before the RTL changes the executable
extent, epoch, and complete return map together. The live fixture matches
both V1 reference engines after activation.

The [V1 replay profiler](docs/v1-replay-profiling.md) records per-context
issue, wait, and publication counts bound to verified executable bytes and
ordered scenario inputs. Compiler consumption of these profiles is pending.

The [software-cache profile](docs/v1-software-cache-rtl.md) adds two guarded
lookups and shares the existing DMA tags and service bandwidth for fills and
flushes. Differential tests cover exact dirty writeback prefixes, private fill
publication, and concurrent ordinary DMA. The profile has its own release gate.

1. Widen recovery capture, then integrate four-context and multicore scheduling. **xhigh** for shared resources and precise faults with outstanding work.
2. Extend automatic tiling to larger kernels and add compiler memory planning, PGO and modulo scheduling. **xhigh** for alias, footprint and lifetime proofs.
3. Map register and SRAM ports to a selected FPGA, measure device resources, close timing and test the board. **high** for device constraints and repeatable measurements.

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

## Static verifier acceptance complete

The [measured matrix](reports/v1-final-audit-progress.json) covers all 163
opcodes, typed modes, implicit effects and system and dynamic-check obligations.
The [qualification checkpoint](reports/v1-qualification-checkpoint.json) records
the closed-gate run. The [final checkpoint](reports/v1-final-verifier-checkpoint.json)
records all 38 stages against the source with public approval enabled.
State model and checker revision 15 require regenerated persisted resume claims.
