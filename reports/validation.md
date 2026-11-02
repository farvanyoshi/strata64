# Validation — 0.10.0

All twenty-four acceptance stages passed; the complete platform is still unfinished.

- **71 Rust integration tests**: 28 architecture tests, nine independent-interpreter tests, four profile tests, eight fault-handling tests, two call-frame tests ten linkage tests and one arithmetic-fault test, eight native architecture tests and one native fault/RTL test. These include deterministic randomized programs and 10,000 malformed binary inputs.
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


## Code objects and separate translation units

- Ten Rust linkage tests check canonical ELF64 ET_REL round trips, local/global
  symbol rules, byte/syllable conversion, branch18/check12 relocation sites and
  signed check ranges, containing-bundle PC bases, branch targets, target
  capacity/profile binding, cross-object readiness/resource joins and malformed
  header/table/metadata rejection. They include 2,000 seeded object mutations and
  every truncated prefix of a representative object.
- **51** CLI result comparisons include 24 seeded/shuffled multi-object branch
  graphs in both evaluators, the documented object example and the legacy source
  linker. Nine CLI rejection cases cover unresolved/duplicate symbols, profile
  mismatches, mixed inputs, missing entry, duplicate options, cross-object RAW
  hazards and source/output preservation. Repeated links reproduce exact ELF and
  map bytes.
- **58** separate-unit result comparisons cover C -> Rust -> C calls, Rust entry,
  shared mutable globals initialized once, private C names colliding between
  files, borrowed caller arrays, zero-length inputs, byte tails/wrapping values,
  cross-file mutual recursion and both call/inlining modes. The resulting code
  object relinks into the identical executable; a one-unit build matches the
  existing compile-calls path exactly. Sixteen rejections cover unresolved/strong
  duplicate definitions, mismatched function/global types and conventions,
  incompatible input layouts, unsupported aggregate call attributes/operand
  bundles/floating-point, frontend failure, unsupported memory profile and overlapping
  output paths. Failed semantic builds preserve prior artifact sets and remove
  temporary files.
- **12** linked programs execute on fetched RTL, comparing all 64 registers,
  **all 1,024 local-store bytes including call frames**, exact issue PC/cycles and
  total cycles. Cases include relocated boot objects, backward entry placement,
  mixed-operation bundles with extensions, both C/Rust directions, shared/private
  globals, caller-owned arrays and cross-file mutual recursion.

The Rust object format is code-only and canonical, with strong symbols and two
PC-relative relocations. This is not a general ELF/MC writer or data/pointer
relocation system. C/Rust files compile separately to LLVM IR, link before
STRATA scheduling/allocation, and emit a whole-program code object. Independent
native-call function objects, archives, native frontend targets and the broader
platform gates remain unfinished. No RTL logic changed; earlier synthesis
reports still characterize that same logic, without physical FPGA claims.


## Scalar software division/remainder

760 independent Python-integer oracle comparisons cover `udiv/urem/sdiv/srem`
at 8/16/32/64 bits plus unsigned 1-bit operations, narrow zero extension, signed
minimum values and sign combinations, high-bit unsigned divisors and seeded
random inputs. Both evaluators agree on normal-path cycle counts; sampled inputs
for each emitted operation/width have identical timing. C and Rust frontend
programs and both resident/spill-all live-value strategies pass. Ten CLI fault
executions reject generated zero-divisor and signed-quotient-overflow cases.

Eighteen division/remainder programs match fetched RTL on results, all 64
registers, all 1 KiB of local memory including frames, every issue PC/cycle and
total cycles. A Rust integration test compares five generated arithmetic-fault
cases across both software engines and RTL, including saved PC/cause/issue/drain
cycles, all registers and all local memory. No hardware or ISA changes were
required; division is compiler-emitted scalar code. This is not native divide
hardware, Rust panic-library support or a source undefined-behavior sanitizer.


## Native calls and verified return targets

60 oracle comparisons cover native/dispatch ABIs in both engines; fifteen native
programs match fetched RTL on all 64 scalar/eight branch registers, full local
memory, every issue PC/cycle and totals. Fourteen reduced cases compare every
1 KiB byte, including stack; the full-profile Rust case compares all 512 KiB.
Reports include cycles, code/frame sizes, memory traffic, compile times and slot
reservation utilization (including guards/nops, not useful-work throughput).

Eight Rust architecture tests cover encodings, reserved operands, quiet entries,
resources, Call18 objects, verified metadata/tampering, metadata exceeding the old
header page, poison cancellation, invalid-target repair and deliberately legal
continuation substitution without claiming protected nesting. A further Rust
regression compares five native fault cases across both engines/RTL: zero,
extension and out-of-range return targets, callee load repair and stack exhaustion.
Saved/final cause, PC, issue/drain cycles, scalar/branch registers and all reduced
memory agree. Bitmap/code writes during running/fault service are blocked, and
complete permission reloads clear seeded stale permissions.

Refreshed coarse synthesis passes with sixteen synchronous code banks and two
synchronous local compute reads, no latches/structural issues, 32,768 permission
bits and 512 branch-register bits. Device-specific RAM/register mapping and
frequency remain unmeasured. Native features remain opt-in.


## Whole-function allocation

318 independent oracle comparisons exercise three strategies in both evaluators
across 21 fixtures. Eight seeded multi-diamond CFGs join coverage of loop/self
PHIs, a three-value PHI cycle, irreducible control flow, nested loops, dead volatile
results, caller-live values, call-loop spills, 80-load pressure, recursion, memory
and division scratch. Identical global recompilation produces byte-identical
assembly/executables. Flag/default/legacy-inline/dispatch/mixed-unit paths pass.

Sixty-six allocation-strategy/fixture cases match fetched RTL on all scalar and
branch registers, complete local memory including stack, every issue PC/cycle and
total cycles. Three pressure cases compare all 512 KiB; the other 63 compare all
1 KiB. Five native fault scenarios also pass under both block-local and global
lowering, comparing saved/final context across both models and RTL. LLVM-native
call verification still establishes targets/timing, not protected call nesting.

Selected block-local -> global comparisons use native calls, the same full
profile, exact arguments and identical boot construction:

| Fixture | Arguments | Cycles | Local bytes transferred | Root frame bytes |
|---|---|---:|---:|---:|
| Loop | 9, 13 | 778 -> 510 | 1280 -> 352 | 96 -> 32 |
| Self PHI | 9, 7 | 608 -> 381 | 1128 -> 320 | 96 -> 32 |
| Three-value PHI cycle | 9, 13 | 862 -> 590 | 1680 -> 672 | 128 -> 64 |
| Memory kernel | 128, 10 | 2004 -> 1669 | 2960 -> 1736 | 160 -> 128 |
| 80-load pressure | 128, 0 | 1882 -> 1882 | 3624 -> 3624 | 864 -> 864 |

Designated cross-block cases require fewer spilled SSA values and lower memory
traffic. No across-the-board speedup is assumed. Detailed reports include compile
time, code size and per-slot reservation utilization, explicitly including nops
and predicated-off instructions. RTL logic is unchanged after the native-call
milestone; its refreshed synthesis report remains applicable. Physical FPGA
mapping/frequency/power and the original full platform remain unfinished.
