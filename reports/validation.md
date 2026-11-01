# Validation — 0.6.0

All sixteen acceptance stages passed; the complete platform is still unfinished.

- **51 Rust integration tests**: 28 architecture tests, nine independent-interpreter tests, four profile tests, eight fault-handling tests and two call-frame tests. These include deterministic randomized programs and 10,000 malformed binary inputs.
- **184 C/Rust comparisons** against an independent integer oracle, using both the cycle model and independent interpreter.
- **17 earlier integer-engine RTL programs**, comparing all 64 final registers and exact issue timing.
- **46 fetched-core RTL differential programs** plus **four terminal-fault tests**. The smaller configuration compares all registers, all 1 KiB of initialized local memory, exact issue cycles/PCs and total cycles. One default-capacity run fills all 32,768 instruction words and accesses the final 64-bit local word at byte offset 524280.
- All sixteen instruction-bank alignments, separate multiply-low/high pipelines, simultaneous M/I operations, host writes and start requests while running, invalid accesses, whole-bundle fault cancellation and older-operation drain are covered.
- Both C and Rust compiled kernels execute through the hardware host-loading and synchronous-fetch path.
- Both RTL modules pass Verilator lint. Full-size scalar-core coarse synthesis passes structural/latch checks with sixteen synchronous instruction banks, 128 KiB of code SRAM, 512 KiB of local SRAM and two synchronous compute-load read ports.
- The independent mathematical dot-product audit still reproduces N+22 cycles and 534 cycles for n=4096. Encoded vector execution is not implemented.

The earlier integer-engine report uses generic gates; the fetched-core report preserves SRAM macros and word-level operators. These counts are not comparable. The local SRAM also has an asynchronous debug port and a host write port; device-specific memory/register-file mapping, timing closure and physical board execution remain unvalidated.

Host-serviced trap handling now compares saved PC/cause, fault issue/drain cycles, resumed total cycles and all registers across both software engines and RTL in five pending-load/multiply scenarios. Software tests additionally preserve async tags, open speculative stores, poison and ACT records, finish prior commits, reject replacement code, handle retraps and refuse incomplete contexts after budget exhaustion. ISA-dispatched handler entry/return and interrupts remain unfinished. General C/Rust compilation, the actual LLVM target backend, vector/FP, DMA/cache/async hardware and threads/multicore remain unfinished.

Reproduce the evidence using `make check`, `make synth` and `make synth-core`. Detailed acceptance and synthesis reports are adjacent JSON files; source SHA-256 checksums identify this packaged source snapshot.


## Typed LLVM backend/runtime increment

- Registered LLVM 22 TargetMachine prototype with a custom typed-IR emission pass, checked scalar memory layout, frame slots/spills, PHIs, local loads/stores/GEP, globals and forced direct-call inlining.
- **76** independent result comparisons across the two software engines, including externally visible local-byte checks for pointer writes, packed objects and memory copies.
- **13** rejection cases cover unsupported/invalid IR, external/indirect/recursive calls, atomics, division, dynamic/oversized frames, incompatible layout, aggregate entry ABI and invalid runtime layout-query signatures. Failed lowering does not write partial assembly.
- **13** typed compiler/runtime programs execute through fetched RTL with result oracles, all-register checks, initialized-memory comparison and exact issue PC/cycles. Includes both C and Rust, 80 simultaneously live volatile loads/spill pressure, allocator bounds, unaligned accesses and both overlap directions of memmove.
- The backend builds with strict C++ warnings against matching LLVM 22 development headers extracted into ignored build/deps. System packages were not changed, and SDK headers/libraries are not redistributed in the archive.

This is a custom TargetMachine prototype, not completed upstream LLVM integration. General calls/recursion, efficient register allocation, MachineInstr/SelectionDAG/GlobalISel, MC objects/relocations, native Clang/Rust targets, standard libraries and the original full platform remain unfinished. New code does not change the RTL hardware; existing synthesis evidence remains applicable to that unchanged RTL. No physical-board claim is made.


## Block-local allocation

84 oracle comparisons validate spill-all and block-local strategies in both evaluators. Coverage includes same-instruction last use, two-block loops, same-block PHI back-edges, ten seeded dataflow graphs, and eighty distinct simultaneously live loads. Thirteen typed RTL cases include the distinct-value pressure and self-loop tests; each executable matches all hardware registers, initialized local bytes and exact issue timing.

Selected measurements (same input/profile, including identical boot prefix):

| Case | Arguments | Cycles: spill → local | Local bytes: spill → local | Frame bytes: spill → local |
|---|---|---:|---:|---:|
| Arithmetic | 6, 7 | 46 → 34 | 96 → 48 | 64 → 32 |
| Memory kernel | 128, 10 | 1942 → 1626 | 3712 → 2448 | 288 → 160 |
| Two-block loop | 9, 13 | 862 → 750 | 1696 → 1248 | 96 → 64 |
| Self-loop PHI | 9, 7 | 616 → 580 | 1240 → 1096 | 96 → 64 |
| Distinct 80-load pressure | 128, 0 | 2390 → 1854 | 5736 → 3592 | 1920 → 864 |

These are simulator measurements for fixed fixtures, not fleet or FPGA speed claims. Register-home counts in regalloc-report.json count assigned SSA values, not concurrent hardware registers. Frame locations and scratch state legitimately differ between allocator strategies. Whole-function allocation, general calls and the full platform remain unfinished. RTL hardware was unchanged in this increment, so previous coarse-synthesis evidence applies.


## Direct scalar call ABI

50 independent oracle comparisons cover nested calls, caller-live values, borrowed local pointers, narrow/pointer/void results, zero to eight arguments, heap/stack isolation and bounded direct/mutual recursion. Three unsupported-call cases reject without partial assembly. Ten real-call programs match fetched RTL on results, all registers, initialized local bytes and exact issue PC/cycles. A separate Rust test compares stack-overflow fault context and every register/local word across both evaluators and RTL; another verifies host retry inside a callee returns through the saved chain, including matching RTL saved context, cycles, every register and local word.

Calls are opt-in software lowering through ordinary branches and a legal-continuation dispatcher. No native call opcode or arbitrary indirect branch was added. The verifier checks the resulting CFG/timing, not nesting integrity or memory-safe stack ownership. The upper half of local memory is reserved for checked call frames and excluded from arena allocation. General linkage, native call metadata, indirect/external/aggregate/variadic/EH/musttail calls and the full platform remain unfinished. RTL logic is unchanged; only its testbench fault-context reporting was extended.
