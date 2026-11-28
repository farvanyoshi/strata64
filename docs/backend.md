# LLVM backend increment

Build an LLVM 22 C++ TargetMachine with a custom IR-to-STRATA emission pass. This first out-of-tree backend uses typed, verified LLVM IR, explicit little-endian 64-bit local pointers, aligned single-function frames and conservative stack spilling. In the default compile-llvm path, direct calls are force-inlined after recursion/indirect-call checks; this is not a general call ABI, SelectionDAG/GlobalISel port or MC object writer.

Supported initial scope: scalar i1/i8/i16/i32/i64 and local pointers; branches/PHIs; integer arithmetic/logic/compare/casts/select; constant allocas; typed load/store and GEP. Integer/array/struct globals, memcpy/memmove/memset, bit counts and integer min/max intrinsics are implemented. Unaligned accesses lower bytewise; signed operations explicitly extend canonical low-bit representations. Floating/vector, atomic/EH, dynamic alloca, general external calls and custom Rust target libraries must fail explicitly rather than fall back to host behavior.

r7 is the 32-byte-aligned frame pointer/stack pointer, initialized below the selected local-memory capacity. Cross-block/PHI values and pressure overflow get eight-byte frame slots; PHIs stage parallel edge copies in separate slots. Scratch registers are caller-local since all supported calls inline. Arguments enter in r8..r15 and return in r8. Frame and global bounds are checked against local capacity; unsupported input memory layouts are rejected. Frame reservation is an ABI obligation for callers providing pointers; this is not a memory-safe compiler.

The legacy Rust text bridge remains available. The new compile-llvm command explicitly chooses the C++ backend. Compiler output is assembled and independently timing/feature verified before ELF emission. No scheduled instruction may silently acquire extra stalls.


## Build and verification

`make backend` builds `build/strata-llc` using LLVM 22 headers/libLLVM. The driver registers a real TargetMachine and adds a custom ModulePass through addPassesToEmitFile. It parses/verifies LLVM IR, rejects recursive/indirect/unresolved calls, force-inlines reachable definitions, runs SROA/InstCombine/CFG simplification, then emits scalar assembly. Output is buffered until lowering succeeds. This is a prototype custom emission pipeline, not a completed MachineInstr/SelectionDAG/GlobalISel backend, native Clang frontend target, MC object writer or stock llc integration.

C uses the installed RV64 LP64 frontend; Rust uses host LLVM IR only where the checked scalar memory layouts agree. CPU-specific intrinsics and unsupported data layouts fail. Empty-layout hand-written IR explicitly adopts the STRATA layout. Entry arguments must be scalar and cannot use byval/sret/inalloca or varargs. Globals require supported integer/aggregate initializers; pointer relocations, TLS and external globals are unsupported.

## Runtime layout

Global objects are initialized at boot, aligned to at least eight bytes from local offset 32. r7 is initialized to `local_capacity - align32(frame_size)`. Every argument and spilled instruction result gets a unique eight-byte slot; entry-block constant allocas receive aligned objects in the same reserved frame. PHIs capture all incoming operands into separate temporary slots before updating any destination. Consequently register pressure cannot exhaust the old 44-register limit, but frame/code capacity can still fail explicitly.

The runtime layout queries `__strata_global_end` and `__strata_frame_base` are reserved compiler hooks with the exact signature `i64 ()`. The backend replaces them with the final global boundary and r7. `runtime/strata.h` uses them to bound an arena below the frame and above globals. Allocations reject zero bytes, non-power-of-two/over-32 alignment and exhaustion; failed allocation leaves the cursor unchanged. Objects/pointers are local-store offsets. The caller must use this ABI's reserved-region rules; arbitrary pointer arguments are not memory-safe.

## Evidence and next work

`test_llvm.py` compares scalar results and selected externally visible local bytes against independent oracles in both software engines. It includes narrow signed values, packed unaligned accesses, globals, pointer loops, allocator failures, zero lengths, both memmove directions, memcpy, Rust no_std and 80 live volatile loads exceeding the old bridge register limit. Rejection tests cover invalid/unsupported IR and leave no partial assembly.

`test_llvm_rtl.py` executes thirteen emitted programs via actual hardware instruction loading/fetch, comparing results, all registers, initialized local bytes and exact issue PC/cycles on small and default-capacity cores.

Next: global register allocation and native call/return ISA/metadata integration; MachineInstr-based instruction selection/scheduling and MC/relocations; custom Clang/Rust targets and core libraries; then vectorization, modulo scheduling, PGO, global-memory placement and install-time STRATA-IR. Cross-block spill lowering is still conservative; block-local allocation reduces traffic without claiming global scheduling quality.

## Block-local allocation increment

Reserve r32..r59 for scalar values whose every use is a later non-PHI instruction in the same basic block. Compute exact last-use intervals and assign reusable homes with linear scan. A register may be reused at an instruction that consumes the old value because all operand fetches precede result placement. Arguments, PHIs and cross-block/back-edge values remain frame-resident. No assumption about source instruction order across CFG edges is made. Existing scratch registers and runtime layout queries remain unchanged.

The standalone driver accepts --spill-all for an independent baseline strategy; emitted assembly identifies the selected allocator and home/spill counts. Compare semantic results and externally visible memory, not compiler-private frame bytes or scratch registers between strategies. RTL must still match every register/byte and issue event for each individual emitted executable.

The register pool is static in the implemented profiles, which do not emit rotating-loop instructions. Any future rotating-register target requires a rotation-aware allocator rather than reusing this assumption. The default compile-llvm path inlines direct calls; the optional call ABI below models clobbers. Emitted memory intrinsics use disjoint scratch registers.


## Optional direct-call ABI

Version 0.6 adds `compile-calls`/`--calls`, skipping forced inlining and emitting all reachable function bodies. Each prologue saves caller SP and continuation ID before storing arguments, and each epilogue restores them before explicit return dispatch. The allocator treats non-intrinsic calls as clobber boundaries: same-block values whose lifetimes span a call must spill. All argument operands are copied before transferring control; callee result placement occurs after continuation entry. Layout-query and memory/bit intrinsics retain their dedicated lowering.

A reserved stack window protects arena memory from later frames. In direct-call mode the frame-boundary query returns the stack floor; the old inline mode's exact frame-base meaning is unchanged. Static per-function size and dynamic available-stack checks both apply. Global initialization precedes the entry function label, so recursive entry bypasses boot initialization. Labels are generated from function IDs and call-site IDs, not source names.

This software ABI does not add native call opcodes, arbitrary computed branches or a verifier proof of call nesting. The Rust assembler/linker can now emit and relocate whole-program branch-based code objects. All emitted branch targets and timing still pass ordinary binary verification. Indirect, unresolved, exceptional, musttail and unsupported aggregate/variadic calls are rejected. See calls.md for the full boundary.


## Translation-unit linkage (0.7)

The standalone backend supports `strata-llc --link output.ll input.ll...`, using
LLVM's module linker in a shared LLVMContext. Each module is independently parsed,
verified and checked for compatible memory layouts before normalizing its layout
and triple. Externally visible functions/globals must have matching LLVM types,
kind/address space and function calling conventions; incompatible declarations
fail before LLVM can coerce or merge them. Internal/private symbols follow LLVM
renaming. Strong duplicate definitions fail. Normal code generation then checks
that every reachable non-intrinsic call has a definition and matching signature.

The Rust `compile-units` driver manages separate C/Rust frontend invocations,
private temporary directories, LLVM linkage, code generation, object assembly,
relocation and final executable verification. Direct-call mode is the default;
`--inline` retains the default single-module compile-llvm ABI. Runtime globals and
continuations are assigned after module linkage, so initialization runs once and
cross-unit calls/recursion use the same checked stack. Cross-language exports
require explicit unmangled scalar C-compatible signatures. Strict type checking
may reject structurally compatible but distinct named aggregate declarations;
aggregate calls already remain outside the supported ABI.

The emitted `.o` is one whole-program code object, not separately emitted native
function objects. The assembler's relocations do not implement an LLVM MC object
writer, native external-call ABI, archives or data/pointer relocations. See
linkage.md for supported commands and object format.


## Software arithmetic (0.8)

The typed BinaryOperator lowering recognizes unsigned/signed division/remainder.
For operations surviving LLVM optimization, it emits restoring arithmetic with a
fixed iteration per source bit and explicit sign correction. Scratch registers
stay outside the r32..r59 allocation pool; no hidden helper call or caller-clobber
boundary is introduced. Generated labels are function-local and participate in
normal object relocation and final binary verification. Zero divisors and signed
quotient overflow branch to an invalid local load, using the existing data-fault
ABI. Earlier LLVM undefined/poison transformations can remove an operation, so
this is an emission contract, not a source-language sanitizer. See arithmetic.md
for numerical behavior, limits and validation.


## Whole-function allocation (0.10)

All typed CLI modes and the standalone backend accept --regalloc
spill-all|block-local|global; --spill-all aliases the first and conflicts with any
explicit strategy. Defaults remain block-local. The global option is orthogonal
to inlined/dispatch/native call selection and separate translation-unit linkage.
It uses fixed-point SSA liveness, edge PHI uses and deterministic interference
coloring; arguments/PHIs can receive homes and real call-live values spill.
PHI edge copies stage all operands in frame temporaries before updating any
home/slot, preserving cycles. See allocation.md for details and measurements.

## Control-flow default in v0.11

Typed commands and standalone emission now default to `--control-flow all`.
`baseline|prepared|counted|all` remain selectable; native-call and allocator
defaults do not change. Loop normalization/proofs, LC preservation, post-allocation
preparation placement, independent verification and baseline fallback are described
in control-flow.md. Historical measurements request baseline explicitly.


## Verified V1 scalar compilation

```sh
make backend
cargo build --offline
target/debug/strata compile-v1 kernel.c entry kernel.elf
target/debug/strata simulate-v1 kernel.elf
target/debug/strata interpret-v1 kernel.elf
```

`compile-v1` accepts one freestanding C, Rust `no_std` or compatible LLVM IR
unit. The bootstrap entry takes no parameters and returns a 64-bit integer
or void. Use an exported symbol such as `long entry(void)` in C or
`#[unsafe(no_mangle)] pub extern "C" fn entry() -> u64` in Rust. Rust uses
host-generated scalar LLVM IR subject to the same layout checks. The
reference single-context deployment uses the lower half of the usable local
store for the arena and globals and the upper half for a checked stack.
Bootstrap initializes globals and the ABI base registers, makes a native
call, and halts at its continuation. The entry saves SP and b0 at frame
offsets 0 and 8 and restores them before issuing the native return.

This path uses baseline scheduling and inlines direct helper calls. Select
`--regalloc spill-all|block-local|global` to compare allocators. The driver
re-encodes the supported scalar operations and resolves branch targets in the
V1 layout. It then emits STRATA04 and verifies the final bytes under the
reference deployment before replacing the output file.

The [scalar compiler report](../reports/v1-scalar-compiler-report.json) records
C and Rust results and cycle counts under all three allocators. The acceptance
suite also compares both engines' full state and traces for the C fixture,
checks frame memory and native transfer timing, and tests rejection with an
existing output file.

### Out-of-line V1 native calls

```sh
target/debug/strata compile-v1 kernel.c entry kernel.elf --native-calls
target/debug/strata compile-units-v1 entry kernel.elf entry.c helpers.c helper.rs
```

Each translation unit goes through its own frontend. The linker checks
external declarations and their integer extension attributes before combining
the LLVM modules. The backend lowers each reachable function independently
and resolves native calls in the final STRATA04 executable. Machine-code
object emission is a separate compiler milestone.

The V1 native path passes the first eight fixed scalar arguments in r8–r15
and later arguments in eight-byte stack words in source order. Supported
scalars are integers, local pointers and binary32. Results use r8. Narrow
integers need declared sign or zero extension, including in stack words.
The compatibility C path uses Clang's little-endian PowerPC64 LP64 frontend
to preserve signedness for 32-bit ABI values.
Rust interfaces can use 64-bit values or pointers when host IR omits a narrow
extension. LLVM layout checks apply before linking.

The caller checks the floor, writes stack arguments into a 32-byte-aligned
area below its fixed frame, and passes the area's base in r7. The callee checks
the incoming argument extent and its own frame space. It saves incoming SP
and b0 in the first two words of its fixed frame, then loads each stack
argument relative to the saved incoming SP. The callee restores that SP on
return. The caller releases the temporary area before reading its fixed frame.
The declared reserved stack bounds the argument area. Live caller values
are spilled across calls. Borrowed caller objects keep their addresses across
nested calls and recursion.

The verifier uses checked b0 facts at a return. Exact legal values select
their continuation, exact illegal values take the fetch-fault edge, and
unknown values retain the full return set. The verifier keeps selected known
stack words distinct across joins to preserve precision. Membership is still
checked at runtime. Images emitted under the previous catalog identity must
be rebuilt.

Tests compare nested C/Rust calls with nine and sixteen arguments,
seventeen-argument recursion, and outgoing stack exhaustion in both engines.
Further compiler work includes additional entry signatures,
V1 control-flow optimizations and compiler-generated full-profile
workloads. [Native compiler report](../reports/v1-native-compiler-report.json)


### Prepared transfers and counted loops in V1

Both V1 compile commands accept `--control-flow baseline|prepared|counted|all`.
Baseline remains the default. Use `prepared` to place target preparation in
existing bundles or `counted` to accelerate supported natural loops. `all`
enables both:

```sh
target/debug/strata compile-units-v1 entry kernel.elf entry.c helper.rs --control-flow all
```

Placement uses the measured bundle distance after register allocation and
reserves b1 for calls, b2 for continuations and b3 for ordinary branches.
A taken register branch uses a preparation with four core cycles of lead
time. Native calls and returns use a matching ready target when available.

For counted Rust builds, the frontend suppresses loop unrolling so the
backend can recognize the original induction variable. LLVM derives the
trip count and zero-trip guard before allocation. Counted
loops initialize LC to N−1 and preserve an enclosing loop's LC across
accelerated children and real calls through frame slots. The final loop
iteration transfers its exit values before discarding loop-carried state.

The driver verifies the final STRATA04 image independently. It reports the
reason if loop recognition retains ordinary lowering or a failed optimized
image requires a verified baseline retry. Compiler-generated prepared
targets and counted edges are resolved in the final layout. Existing V1
instruction encodings and catalog identity remain valid. Handler contracts
must be regenerated for checker revision 20.

The [control-flow compiler report](../reports/v1-control-compiler-report.json)
records code and peak frame bytes, scalar local-memory traffic, compile
time, fetch counters and cycle counts from both engines. Slot utilization
counts encoded operation slots in accepted bundles over eight slots per
core cycle. Tests compare the complete state and traces, independently
check transfer timing, and exercise warm targets, loop-buffer hits, nested
native calls, zero/one-trip cases and verified baseline fallback.

### Reference workloads from C and Rust

The two [workload sources](../examples/v1-workloads) build freestanding
STRATA04 images for binary32 dot product, tiled integer matrix multiplication,
unsigned LEB128, CRC32C, AES-128, DMA copy and pointer chasing. CRC and AES have
separate entry points. The programs use ordinary C and Rust control flow and
scalar arithmetic. Target-specific operations use the declarations in
[strata_v1.h](../runtime/strata_v1.h) and [strata_v1.rs](../runtime/strata_v1.rs).
The API passes binary32 values as bit patterns and uses 32-byte-aligned local
addresses for vector operands. DMA copy and asynchronous global loads issue
and consume their own waits. Buffer pointers and transfer addresses remain
subject to final executable verification.

The V1 backend preserves symbolic labels through emission and encodes the
typed operations in the final image. Functions using these builtins can use
direct predicates for comparisons immediately followed by their sole branch.
Under global allocation they can stage small parallel PHI copies in scratch
registers. The verifier preserves ranges
and alignment through constant shifts, bit masks and congruence joins. It
widens numerical facts on feedback edges and keeps time and external progress
bounded across repeated waits. The checker independently validates the
resulting certificate. Existing compiler command defaults and the V1 encoding
are unchanged.

```sh
make backend
cargo build --offline
python3 scripts/test_v1_workload_compiler.py
```

The command leaves verified images in `build/v1-compiled-workloads/`. The
[workload report](../reports/v1-workload-compiler-report.json) binds the source
and image hashes to compilation time, executed cycles, code size, issued
bundles and operations, publication bytes, and external event counts. The
tests seed the buffers and replay the required events via the Rust execution
API. [The fixture layout](../examples/v1-workloads/README.md) documents the
inputs and outputs. General LLVM vector and floating-point IR lowering,
automatic tiling, and automatic memory placement are separate backend work.

### Optional LLVM MC emission

Use `--v1-backend mc` with `compile-v1` or `compile-units-v1`. The existing
assembly backend is selectable as `--v1-backend assembly`.
The selector and control scheduler still produce the existing operation
representation. The MC path converts each scheduled operation to an LLVM
`MCInst`, retaining symbol operands as MC expressions. The compiler passes
bounded binary records carrying the V1 catalog identity to the Rust driver.

The driver validates the records, constructs the normal V1 code object and
relocations, and uses the verified STRATA04 linker. The CLI replaces output
only after verification. Both paths use the same allocator, ABI,
control-flow options and final verification requirements. Frontend acceptance
compares the final image bytes across both paths before executing the fixtures
in the reference engines.

### Post-allocation MachineInstr path

The V1 compiler defaults to `--v1-backend machine`, which puts an LLVM machine representation between
the selector and the MC emitter. Build with LLVM 22 TableGen
(`llvm-tblgen-22` or an LLVM 22 `llvm-tblgen`). The build derives register
banks and instruction descriptors from the V1 catalog and architecture
register inventory. The backend builds one LLVM machine function per
emitted function, retaining label boundaries and bundles. It attaches the
physical register operands and implicit effects of the current lowering
subset before lowering the bundles back to MC.

The machine path also uses virtual registers and a machine CFG for the
block-local and global home allocators. Machine PHI operands record uses on
predecessor edges, and a register mask represents clobbered homes across
real calls. Spill-all continues to give each SSA value a frame slot.
The machine backend lowers frame-index operands with the existing checked
frame layout. It places preparations on machine bundles, using the
catalog's issue class and the minimum number of core cycles before the
transfer. LLVM loop analysis still recognizes eligible counted loops
before machine lowering. Counted-loop operations and counter preservation
then pass through the machine representation.

Run frontend acceptance to compare executable bytes across assembly, MC,
and machine paths. Both diagnostic options continue to use the final-byte
verifier.

### Binary32 and fixed-width floating-point lowering

The V1 compiler lowers ordinary binary32 add, subtract, multiply and fused
multiply-add with the architecture's IEEE rounding and NaN behavior. It uses
scalar registers for the low 32 bits. The supported fixed-width vector is
`<8 x float>`, with 32-byte-aligned loads and stores, lane-wise arithmetic,
and constant-index extraction. Vector temporaries use aligned frame slots.
Programs requiring constrained FP or a non-IEEE denormal mode are rejected.

### Freestanding V1 C and Rust frontend profile

`--v1-frontend freestanding` lets the V1 driver build the
[C and Rust binary32 dot sources](../examples/v1-f32-dot) directly.
The driver asks Clang and rustc for optimized LLVM IR with a 256-bit
SLP width. Clang uses freestanding headers and exposes `__STRATA_V1__`.
Rust exposes `cfg(strata_v1)` and uses the `no_std` target configuration
in [strata64-v1.json](../runtime/targets/strata64-v1.json).
Both select a little-endian LP64 ELFv2 frontend ABI to retain signed
and unsigned narrow parameter and result attributes across LLVM linkage.
This profile uses unsigned C `char` to match Rust `core::ffi::c_char`.
The STRATA backend checks layouts and signatures, assigns the V1
calling convention, and verifies the final STRATA04 image.

```sh
cargo build --offline
make backend v1-rust-sysroot
target/debug/strata compile-v1 examples/v1-f32-dot/dot.c entry dot-c.elf \
  --v1-frontend freestanding --native-calls --regalloc global
target/debug/strata compile-v1 examples/v1-f32-dot/dot.rs entry dot-rs.elf \
  --v1-frontend freestanding --native-calls --regalloc global
python3 scripts/test_v1_binary32.py
```

The sysroot build uses Cargo's custom-target and build-std features with
the installed compiler's matching vendored `rust-src` component. The
tool enables those features in its child process and builds offline.
`STRATA_V1_RUST_SYSROOT` selects an alternate built sysroot. The core
and compiler-builtins artifacts support Rust frontend compilation.
The executable contains STRATA code produced from LLVM IR. Calls to
library functions that survive optimization still require supported
STRATA definitions or lowerings.

The installed frontends use PowerPC64LE as their LLVM IR target.
See the [standalone STRATA target build](v1-native-frontends.md) for
the optional native Clang and rustc profile. Existing scalar workflows use the
compatibility frontend by default. The tests cover 24 dot scenarios in both engines and mixed
C/Rust calls with signed and unsigned 32-bit values, a high-bit C character,
and a borrowed
32-byte-aligned object. An incompatible result signature, unavailable
sysroot, and unknown frontend profile preserve existing output.

### Explicitly tiled DMA matrix multiplication

The C and Rust DMA matrix fixtures use an explicit affine layout for a
one-row by ten-column result, with a reduction dimension of two. Each
input tile holds two packed eight-lane rows. The runtime builtins
`__strata_v1_dma_get_start` and `__strata_v1_dma_wait` accept constant tags
0–7. The compiler emits a tagged `dma.get` and a separate consuming wait,
allowing the second request to overlap the first tile's computation. The
fixtures check empty input, the last two columns, destination canaries,
checkpoint replay with a transfer in flight, and actual vector MAC issue
between the first wait and second response. Automatic tile selection and
insertion of DMA into ordinary LLVM loops remain future compiler work.

```sh
cargo build --offline
make backend
python3 scripts/test_v1_dma_matrix.py
```
