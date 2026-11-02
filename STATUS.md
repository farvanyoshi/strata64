# Implementation status — version 0.10

**The complete platform remains unfinished.** The scalar foundation includes independent evaluators, fetched RTL, checked calls, canonical code objects and separate C/Rust/IR translation units. No full-ISA or FPGA-board completion gate is claimed.

| Planned subsystem | Implemented and tested | Remaining before the full gate |
|---|---|---|
| Architecture contract | Scalar encodings/latencies, experimental ABI, memory/speculation semantics, four fingerprinted software/hardware profiles | Full opcode allocation, vector/FP numerics, privilege/traps, rotation, threading, DMA, cache, atomics, code staging and full ABI |
| Software reference | Independent Rust interpreter and cycle/event model covering all 52 enabled scalar instructions; cross-checks of values, poison, predicates, local bytes, issue timing, waits and ACT/SSB behavior | Vector/FP and other instruction families, full memory hierarchy/DMA/cache, thread/core models, ISA-dispatched traps and interrupts |
| Assembler/container | Labels/bundles/extensions, disassembly, canonical ELF64 code objects with scoped/exported symbols and branch/check relocations, verified code linking/maps, target-bound executables/images | Data/pointer relocations, archives/general linker/debugger, indirect-target metadata, staged executable regions and physical host loader transport |
| Verifier | Binary structural/CFG analysis, RAW/WAW and predicate rules, future writeback reservations, SSB/tag limits, conservative joins/loops, feature allowlists and code capacities | Call/return quiet points, rotating/indirect paths, DMA lifetimes, full speculation provenance/security rules |
| Compiler | LLVM TargetMachine prototype; typed scalar local memory/globals/PHIs; block-local allocation; opt-in direct-call ABI with checked frames, caller-live spills and bounded recursion; legacy inlining preserved; checked LLVM linkage of C/Rust/IR units | Native call ISA/metadata, indirect/unresolved/variadic/aggregate/EH calls, global/rotating allocation, MachineInstr/MC objects, native frontend/core targets, vectorization/PGO/global memory planning |
| Runtime | One-time globals, isolated checked call stack, continuation dispatcher, bounded local arena/memory helpers, compiler-emitted scalar div/rem and host trap service | Wider arithmetic helpers, general linkage/standard libraries, instruction-level traps/mailboxes, shared allocation and native Rust target/core |
| RTL | Fetched 2M/2I/1B single-context core, synchronous banked instruction SRAM, two synchronous local load ports, byte stores, multiply-low/high pipelines, predicates/branches/nops, terminal fault cancellation and prior-operation drain; previous integer issue engine retained | Full 8-issue mix, vector/FP/X units, ACT/SSB/async/DMA/cache hardware, branch preparation, AXI, ISA-dispatched traps/interrupts, four contexts and two cores |
| FPGA delivery | Full-capacity coarse core synthesis with SRAM/operator counts, synchronous-read/latch/structural checks; earlier engine generic-cell synthesis | FPGA register-file/SRAM port mapping, device selection, technology mapping, clock constraints, place/route, timing closure, board execution |
| Benchmarks | Scalar kernels from C/Rust on software and fetched RTL; memory/speculation/async examples; independent integer oracles and mathematical §14 audit | Encoded vector dot product/matrix multiply, real parsing/crypto/DMA workloads, throughput/power measurements |

## Newly validated behavior

- Independent interpreter tests cover all enabled opcodes, random arithmetic/memory sequences, ACT eviction, 16 async tags, byte forwarding, poison, commit visibility, timed waits and faulting-bundle cancellation.
- Buffered stores now invalidate pre-existing ACT records immediately upon buffering. Without this fix, `ld.c` could incorrectly retain a stale value despite store-buffer forwarding. The software profile semantics revision is now 3 and old compatibility fingerprints are invalidated.
- The old functional mode that drained every bundle has been removed. `run --functional` and `interpret` use the independent evaluator and preserve observable commit/wait timing.
- Fetched RTL tests compare all 64 registers, all test local-store bytes, exact issue PCs/cycles and total cycles. They exercise every bank alignment, mixed multiply latencies, simultaneous M/I operations and C/Rust frontend output.
- A full-size RTL test fills all 32768 code syllables and accesses the last word of the default 512 KiB local store, in addition to reduced-capacity differential tests.
- Separate RTL fault tests check whole-bundle cancellation and prior-pipeline draining. Host-serviced load/multiply trap and retry states now agree across the two software engines and RTL. Instruction-level handler dispatch and interrupts remain unfinished.
- Distinct default and test core profiles prevent reduced RAM capacities from being presented as the reference hardware configuration. ELF loading rejects unsupported instructions, wrong descriptor hashes and excess code capacity.

## Next implementation gates

1. Finish the full normative ISA supplement: remaining encodings, FP contract, rotation, global ordering, DMA/cache, and instruction-level handler/interrupt rules.
2. Expand both reference evaluators and the verifier together by feature profile; implement explicit memory hierarchy and instruction-level trap behavior.
3. Extend the LLVM TargetMachine prototype with native call/return ISA/metadata, global allocation/MachineInstr codegen, MC output and native frontend/core-library support.
4. Add X/F/vector, speculative/async/DMA/cache hardware and branch preparation to the fetched scalar core, with differential tests for each feature.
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
native function objects, branch preparation, the full ISA/memory hierarchy and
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
MachineInstr/MC, general object data/linkage, branch preparation, vector/FP, full
memory hardware, executable staging, threads/multicore and physical FPGA work
remain. No protected call stack, hardware authentication, board fit or clock
frequency is claimed.
