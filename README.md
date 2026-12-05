# STRATA-64 experimental implementation

Version 0.12 provides a working scalar software platform and fetched scalar, binary32/vector, and complete X-class RTL profiles. **The complete ISA implementation, production LLVM backend, runtime, multicore platform and FPGA integration remain unfinished.** See [STATUS.md](STATUS.md) for the full feature matrix.

## Complete architecture baseline

The full [architecture specification 1.0](docs/spec/README.md) now defines the
proposal's instruction families, encodings, numerical/memory behavior, ABI, traps,
threads and executable lifecycle. Start with its [review summary](docs/spec/summary.md)
and [source decision ledger](docs/spec/decisions.md). This is a normative design
baseline; the full reference profile is explicitly unimplemented. Existing scalar
profiles, binaries and compiler defaults retain their separate experimental contract.
Run `make check-spec` for offline specification consistency checks.

## V1 reference foundation

The [four-phase reference-engine implementation](docs/reference-v1-progress.md)
has started with shared decoding,metadata and static analysis. See the
[foundation interfaces](docs/reference-v1-foundation.md) for opt-in field tools
and their limits. V1 execution is not enabled; legacy compiler and scalar engines
retain their existing behavior. The production verifier now uses [one unified state model](docs/v1-state-model.md) across inference, lifecycle transitions and independent checking. The [unified verifier work](docs/v1-verifier.md)
has checked range/resource/annotation analysis, a [separate invariant checker](docs/v1-invariant-checker.md) and independent reduced-oracle
tests. The static verifier is complete within its documented proof limits.
`verify-v1` checks a STRATA04 image or canonical deployment manifest through
the public approval path described in the [verifier acceptance record](docs/v1-final-acceptance.md).

The [Step 2 common foundation](docs/v1-step2-progress.md) is complete, including
independent certificate checking and architectural fault handling. Its historical
[203-test/33-stage checkpoint](reports/v1-step2-gate.json) is source-bound.
Step 3 covers bounded variable DMA, captured parameters, joint-state deployment
checks and independently checked speculation and assertion evidence. See the
[five-area record](docs/v1-verification-areas.md) and
[retained recovery evidence](docs/v1-recovery-evidence.md).
The versioned [execution-content identity](docs/v1-execution-binding.md) avoids
circular resume-digest binding. [Canonical contracts](docs/v1-resume-contracts.md)
now derive complete checked joint facts and validate persisted digests. The [concrete resume matcher](docs/v1-runtime-resume.md) now checks one complete
joint-state alternative and original generations, deadlines and external effects.
Engine capture adapters and enforcement remain later work. The [static handler policy](docs/v1-handler-policy.md)
checks the allowed subset before fault and special-control dispatch, with
read-only checked issue-site evidence. [Ownership handoff proofs](docs/v1-handoff-proofs.md)
validate producer completion, release and consuming receiver authorization.

The [A/C verifier gate](reports/v1-step3-ac-gate.json) covers memory/DMA/cache and
joint deployment resources, including checked mailbox ownership and inactive
staging. Read the [proof limits](docs/v1-ac-completion.md) before interpreting
this as general program acceptance. The [B/E gate](reports/v1-step3-be-gate.json)
completes the five Step 3 areas with nominal speculation, scaled bounds, ACT/SSB
provenance and independently checked assertions. Its [obligation matrix and
limits](docs/v1-be-completion.md) document Step 3's conservative proof techniques.
The [Step 4 implementation](docs/v1-approval-design.md) adds core-specific images
within one joint analysis, deployment-bound contracts and private immutable
approval construction. Its [historical checkpoint](reports/v1-step4-gate.json)
records the implementation before public approval.

The [final verifier matrix](reports/v1-final-audit-progress.json) closes all
1,465 obligations, with active encoded fixtures for all 163 opcodes. Both the
qualification and enabled-source runs use source-, tool- and artifact-bound
checkpoints. The [V1 installation and replay interfaces](docs/v1-installation.md)
complete the shared foundation. The [V1 functional interpreter](docs/v1-functional.md)
now runs installed images through `interpret-v1`. The Rust replay interface
supplies external events for DMA, software cache, mailboxes and remote-local
access, and the installer can activate verified staged code. The interpreter
passed the [Phase 2 gate](reports/v1-functional-gate-checkpoint.json). The
[independent V1 cycle/event simulator](docs/v1-cycle.md) runs verified shared
images with `strata simulate-v1 <image.elf> [--max-cycles N]`. The Rust API
supports explicit events, checkpoints and joint per-core images. The
[Phase 3 gate](reports/v1-cycle-gate-checkpoint.json) records the numerical,
timing and recovery checks. The [Phase 4 conformance matrix and harness](docs/v1-reference-conformance.md)
record passing capacity, live replay, numerical and workload tests for both
V1 reference engines. The [V1 scalar compiler](docs/backend.md#verified-v1-scalar-compilation)
emits verified STRATA04 images from freestanding C and Rust `no_std`,
including out-of-line native calls across translation units, prepared transfers
and counted loops. The [reference workload sources](examples/v1-workloads)
build from both languages and execute as verified V1 images in both engines.
The [freestanding frontend profile](docs/backend.md#freestanding-v1-c-and-rust-frontend-profile)
builds the binary32 dot products directly from C and Rust source. Rust uses
an offline core sysroot built from the matching vendored `rust-src` component.
The [standalone STRATA frontends](docs/v1-native-frontends.md) add
`strata64-unknown-none` to Clang and rustc. Use `--v1-frontend native` to compile
with their target-specific LLVM IR and the verified STRATA linker.
The opt-in [loop optimization modes](docs/v1-loop-optimization.md) add
automatic binary32 vectorization and double-buffered inbound DMA tiling
for bounded scalar loops. The [fetched V1 vector profile](docs/v1-fetched-vector.md)
executes aligned vector memory and scalar/eight-lane binary32 arithmetic,
with timing and state compared against both reference engines. The
[fetched V1 crypto profile](docs/v1-fetched-crypto.md) adds CRC32C and both
directions of AES rounds. The [full X profile](docs/v1-fetched-x.md) also
runs SHA-256 steps, LEB128, carryless multiply, bit permutations and byte
matching. The [typed-vector profile](docs/v1-fetched-typed-vectors.md)
exercises both F slots, integer vectors and binary32 reductions. The
[IEEE profile](docs/v1-fetched-ieee.md) adds the other floating formats,
typed conversions and exact bf16 dot accumulation. The [full F profile](docs/v1-fetched-full-f.md)
also runs the bit-exact binary32 approximation instructions. The
[base integer and local-memory profile](docs/v1-fetched-base.md) adds
all ordinary local access forms, dual gather and the remaining integer
operations that use the general-purpose registers and predicates. The
[rotating profile](docs/v1-fetched-rotating.md) exercises loop setup, kernel
and epilogue rotation, and delayed writes to physical registers. The
[store-buffer profile](docs/v1-fetched-store-buffer.md) adds speculative
stores, byte-equivalent forwarding, and fixed 16-cycle commit. The
[poison profile](docs/v1-fetched-poison.md) adds speculative loads,
recovery checks and poison on scalar and vector writebacks. The
[alias-capture profile](docs/v1-fetched-act.md) adds alias checks, checked
reloads, and a 32-entry physical alias-capture table. The
[trap-record profile](docs/v1-fetched-trap-record.md) adds explicit traps
and saved fault addresses with a disabled trap vector for host service. The
[handler profile](docs/v1-fetched-handler.md) runs a verified supervisor
handler with a separate register bank and preserved user state. The
[repair profile](docs/v1-fetched-repair.md) adds physical saved-register
repairs and checks the proposed restart PC against decoded bundle starts.
The [checked-return profile](docs/v1-fetched-eret.md) uses live hardware
registers and local SRAM readback to authorize quiet supervisor retries and
alternate restarts.
The [async profile](docs/v1-fetched-async.md) adds tagged DRAM and shared
reads, stores and atomics, consuming waits, and fences with Mode F publication
and Mode T deadlines.
The [inbound DMA profile](docs/v1-inbound-dma-staging.md) adds two leased
transfer slots for linear and signed-stride 2D reads, 32-byte service slices,
and atomic publication in Modes F and T.
The [outbound DMA profile](docs/v1-outbound-dma.md) adds leased local sources,
ordered external writes, and retained byte prefixes on failure.
The [list-DMA profile](docs/v1-dma-lists.md) adds leased descriptor reads,
atomic gathers, and ordered scatter with separate byte and block progress.
The [global copy profile](docs/v1-dma-copy.md) adds ordered copy requests
with explicit overlap snapshots in the trusted fabric.
The [instruction staging profile](docs/v1-ifetch.md) adds tagged DMA into
inactive instruction banks and checks fresh host code and return-map uploads.
The [staged activation profile](docs/v1-fetched-activation.md) uses consumed
staging receipts and stopped SRAM readback to install a verified suffix and
its complete return map in one epoch change.
The [V1 replay profiler](docs/v1-replay-profiling.md) reports issued bundles,
waits, and published memory bytes for an exact verified executable and
external scenario.
The [software-cache profile](docs/v1-software-cache-rtl.md) adds dual lookups
and explicit fill and flush commands on the shared DMA service.

## What works

- Dependency-free Rust assembler/disassembler, canonical ELF64 code objects, symbol/branch-relocation linking, executable containers and verified loading.
- Binary control-flow timing/resource verification, including future writeback reservations and target feature checks.
- A cycle/event simulator and an **independently evaluated interpreter** covering all 57 enabled scalar instructions: arithmetic, local memory, poison, ACT, SSB, async reads and timed waits.
- A C++ LLVM 22 `TargetMachine` prototype with typed IR validation, scalar memory/globals, PHI staging, checked calls and three allocation strategies. Prepared control and proven counted loops are enabled by default; native calls and global allocation remain opt-in. The legacy Rust text bridge remains available.
- Initial local arena and memory-copy/fill/move runtime support. Both C and Rust memory kernels execute on the scalar models and fetched RTL.
- A fetched **2M/2I/1B scalar core** with synchronous banked instruction SRAM, local memory, 3-/4-cycle multiply pipelines, predicates, precise host-serviced faults, prepared target buffers and a tagged counted-loop buffer. The earlier host-fed integer issue engine remains a separate profile.
- Target-bound executables and verified hexadecimal loader images with manifest files.
- Architectural tests, independent integer oracles, RTL differential traces and reproducible synthesis scripts.

## Loop exit lowering in v0.12

Typed compilation now defaults to `--loop-exits split`, retaining `staged` for
v0.11 comparisons. Eligible counted loops copy final exit-PHI values only on
exit. All three allocators reduce cycles and local traffic on the designated
fixtures, with unchanged frame sizes. Baseline/prepared-only code and loops
without exit PHIs retain identical executable bytes. ABI, allocator and ISA/RTL
contracts are unchanged; existing v0.11 binaries remain compatible.

See [loop exit lowering](docs/loop-exits.md) and
[measured staged/split comparisons](reports/loop-exits-summary.md).

## Control flow in v0.11

Typed commands and the standalone backend default to `--control-flow all`.
Use `baseline`, `prepared`, `counted` or `all` to compare strategies. Native calls
still require `compile-native` or `--native-calls`; allocation still defaults to
block-local. Eligible loops preserve LC across nested loops and real calls.
Final-byte verification can re-emit the baseline when an optimization exceeds
capacity or cannot be verified. Caching and counter state match both evaluators
and fetched RTL, including fault/repair paths and full-capacity configurations.

See [control-flow compilation](docs/control-flow.md) and the
[versioned ISA/loading supplement](docs/prepared-control.md). Measurements include
regressions: counted PHI staging can increase cycles, traffic and code size.
Changed ISA/profile fingerprints require rebuilding scheduled artifacts.

## Build and run

Requires Rust/Cargo, Python 3, Clang, Icarus Verilog, Verilator and Yosys on PATH. The new backend also requires clang++, LLVM 22 development headers and the LLVM 22 shared library. Cargo has no registry dependencies. Once these prerequisites are available, builds and checks need no network access.

```sh
cargo build --offline
make demo
make backend     # compile C++ LLVM target driver
make check-llvm  # typed frontend/runtime and fetched-RTL tests
make check-control # prepared/counted modes, defaults, faults and fetched RTL
make check-linkage # objects, separate C/Rust/IR units and fetched RTL
make check
make synth       # earlier integer engine, generic gates
make synth-core  # fetched core, coarse logic and SRAM macros
```

From this directory:

```sh
mkdir -p build
cargo run --offline -- compile examples/arithmetic.c kernel build/c.elf
cargo run --offline -- run build/c.elf --arg 6 --arg 7
# r8=43
cargo run --offline -- interpret build/c.elf --arg 6 --arg 7
# r8=43, independently evaluated
cargo run --offline -- compile examples/arithmetic.rs kernel build/rust.elf
cargo run --offline -- compile examples/sum.ll sum build/sum.elf
cargo run --offline -- run build/sum.elf --arg 100
# r8=4950
cargo run --offline -- asm examples/memory.s build/memory.elf --profile rtl-scalar-core
cargo run --offline -- verify build/memory.elf
cargo run --offline -- image build/memory.elf build/memory.hex --profile rtl-scalar-core
cargo run --offline -- run build/memory.elf --trace build/trace.csv --dump-local build/local.bin
cargo run --offline -- asm examples/async.s build/async.elf
cargo run --offline -- run build/async.elf --timed --wait 600 --external 500
cargo run --offline -- machine rtl-scalar-core
```

`run --functional` aliases the independent `interpret` engine. Both preserve wait and commit timing that can affect control flow; the interpreter does not model delayed register writeback. Its CSV traces contain issue events only. `run` also accepts `--max-cycles N` and up to eight `--arg N` values. `--dump-local` writes raw little-endian local-store bytes.

`profile` reports execution counters, not the future compiler's PGO format. `link` resolves canonical code objects and verifies the relocated executable; the old all-assembly source-concatenation form is also supported. `schedule` remains an alias for the restricted compiler pipeline, not the planned portable STRATA-IR installer.

## Machine profiles and loading

| Profile | Execution boundary | Local/code capacities |
|---|---|---|
| `reference-scalar` | Software, all enabled scalar operations | 512 KiB / 128 KiB |
| `rtl-i1` | Host-fed 2I/1B engine; no load/store or multiply | No local store; host supplies code |
| `rtl-scalar-core` | Fetched 2M/2I/1B core, including multiply and local loads/stores | 512 KiB / 128 KiB |
| `rtl-scalar-core-test` | Same fetched core, smaller memories for tests | 1 KiB / 4 KiB |

`asm` and `compile` accept `--profile NAME`. ELF records the selected profile and its compatibility fingerprint; loading rechecks the exact code and target support. The loader image command also verifies against its explicit target and writes one 32-bit syllable per line plus a `.json` manifest. These fingerprints identify compatibility; they are not signatures.

The hardware host protocol is documented in [docs/scalar-core.md](docs/scalar-core.md). A physical FPGA loader/bus bridge has not been implemented.

## Compiler paths and limits

The legacy `compile` bridge accepts one function returning `i64`, up to eight `i64` arguments, integer arithmetic/logic/shifts, comparisons, `i64` select, `i1` zero extension, branches and `i64` PHIs. Unsupported types and instructions fail explicitly. C examples use 64-bit `unsigned long` on the installed host; Rust examples use `u64` and `#![no_std]`.

The legacy bridge is still limited to this pointer-free subset. The new `compile-llvm` path uses the C++ TargetMachine described below; neither path is a general C/Rust cross compiler yet.

## Validation and limits

`make check` runs Rust tests, both frontend/interpreter oracles, the earlier integer-engine tests, fetched-core differential/fault tests, the mathematical PDF dot-product audit, opcode consistency, formatting, Clippy and lint. Reports go to `build/` and packaged reports to `reports/`.

The fetched-core tests compare all registers, all 1 KiB of test local memory, every issue cycle/PC, and total cycles. They cover all instruction-bank alignments, early legal load use, mixed multiply latencies, host writes/start requests during execution, runtime faults and older-pipeline drain. A separate default-capacity run fills all 128 KiB of instruction SRAM and accesses the final 64-bit word of the 512 KiB local store. C and Rust compiled examples execute on fetched RTL.

The core synthesis script preserves full-size SRAM macros and checks synchronous read inference and absence of latches. Its word-level counts cannot be compared directly with the earlier integer engine's generic gate counts. Neither report establishes FPGA fit, LUT/DSP usage, clock frequency, power or board execution.


## Host-serviced faults (0.3)

The Rust library saves `Fault { pc, cause, reason, issue_cycle, ready_cycle }` after draining older fixed-latency effects. Inspect `machine.fault`, call `service_fault` with a trusted host callback, then `resume` using the identical executable words. `repair_register` clears poison and invalidates that register's ACT record. Context, outstanding async tags and open store-buffer epochs survive. The standalone CLI still reports a fault and exits; it is not an interactive handler runner.

The fetched RTL exposes `trap_ready`, saved fault PC/cause/cycle, register repair and `trap_resume`; existing stopped-state local-memory writes allow host repairs. Resume preserves registers and memory, whereas start/reset remains a destructive restart. Code writes while faulted are blocked. Handler servicing is outside modeled core time. These are host-serviced handlers, not instruction-level trap dispatch, privilege or interrupts. See [docs/faults.md](docs/faults.md).


## Typed LLVM backend (0.4)

```sh
make backend
cargo run --offline -- compile-llvm examples/memory_kernel.c kernel build/memory.elf --profile rtl-scalar-core-test
cargo run --offline -- run build/memory.elf --arg 128 --arg 10
# r8=388
cargo run --offline -- compile-llvm examples/memory_kernel.rs kernel build/rust-memory.elf --profile rtl-scalar-core
cargo run --offline -- run build/rust-memory.elf --arg 128 --arg 10
# r8=345
cargo run --offline -- compile-llvm examples/arena_kernel.c kernel build/arena.elf
cargo run --offline -- interpret build/arena.elf --arg 16 --arg 8
# r8=112
```

`compile-llvm` accepts `.c`, `.rs` and verified textual `.ll`. C uses Clang's RV64 compatibility frontend to obtain scalar LP64 IR; Rust uses the installed host frontend with compatible scalar layout. The backend checks supported memory-type sizes/alignments and selects its own STRATA data layout. This does not install native STRATA Clang/rustc targets. Unsupported IR fails explicitly. Direct calls must inline; recursion, indirect/external calls, vector/FP, atomics/EH and dynamic allocas remain unsupported. The registered TargetMachine is built into our driver; stock `llc` is unchanged. There is no LLVM MC object writer or native call/return ABI yet. Rust-side code objects and the opt-in explicit-branch call ABI are described below.

Block-local scalar values use last-use-based homes in r32..r59. Arguments, PHIs, cross-block/back-edge values and pressure overflow still use eight-byte frame slots. No general parity with an optimized compiler is claimed. r7 reserves a downward frame below local-store capacity, global objects start at offset 32, and pointer arguments must not alias reserved globals/frame storage. Use `runtime/strata.h` for a local arena bounded by backend layout queries. There is no shared/global allocator, deallocation, standard library or Rust target core library.

`scripts/build_llvm.py` finds installed headers or the private `build/deps/sysroot/usr/include` used in this session; overrides are `LLVM_INCLUDE_DIR`, `LLVM_LIB_DIR` and `CXX`. `STRATA_LLC` overrides the CLI's backend executable. No build script downloads dependencies. The session's matching Fedora llvm-devel RPM was downloaded and extracted only inside ignored `build/deps`; it is not redistributed in the source archive. Install matching development headers or provide the overrides on a fresh checkout. `make clean` retains that private dependency cache.

See [docs/backend.md](docs/backend.md) for ABI and remaining backend work.


## Register allocation (0.5)

The typed backend now reuses registers for values confined to a basic block. It excludes PHI operands (including self-loop edges) and all uses outside that block. Scratch registers remain separate. The standalone `build/strata-llc input.ll entry output.s local_bytes --spill-all` retains the previous strategy as a reference; omit the flag for block-local allocation. Assembly headers identify strategy, frame size and numbers of SSA homes/spills; home counts describe SSA values, not simultaneous physical registers.

`scripts/test_regalloc.py` compares both strategies in both evaluators against independent scalar/memory oracles, including seeded dataflow graphs and 80 live distinct loads. `reports/regalloc-report.json` lists exact input arguments, cycles, local-memory traffic, code bytes and frame bytes. Compiler-private frames and scratch registers may differ across strategies; each emitted executable must independently match RTL exactly. This remains a local allocator, not whole-function liveness, coalescing or modulo/rotating allocation.


## Direct scalar calls (0.6)

```sh
make backend
cargo run --offline -- compile-calls examples/memory_kernel.c kernel build/calls.elf --profile rtl-scalar-core-test
cargo run --offline -- run build/calls.elf --arg 128 --arg 10
# r8=388, with a real call to mix rather than forced inlining
make check-calls
```

`compile-calls` is opt-in; `compile-llvm` retains forced inlining. The standalone backend accepts `--calls` and optionally `--spill-all`. Direct calls use r8..r15 for scalar arguments, r8 for results, checked per-call frames under r7, and explicit branches plus a continuation-ID dispatcher. Callee-clobbered values live across calls spill in the caller frame. Nested and mutually recursive scalar calls work within stack capacity. Globals initialize once, including when the entry function recursively calls itself.

The upper half of local memory is reserved for the stack (raised/aligned above globals if necessary). In this ABI, `__strata_frame_base()` returns that reserved floor, so the arena cannot overlap future callee frames. Prologues check capacity before changing r7; overflow becomes a data-access fault through an explicit invalid load. The old inline ABI still returns its final entry frame base from that query. External pointers must respect the chosen ABI's reserved regions; legitimate caller-owned objects can be passed to callees.

These are real direct calls in a software ABI over existing branch instructions. Native b-register call/return opcodes, indirect/external/variadic/aggregate/exceptional/musttail calls, LLVM MC output, independently compiled native-call functions and verified call nesting remain unfinished. Return dispatch is linear in the number of call sites. `cargo test` includes call-frame tests requiring the built backend and Icarus; `make check` builds the backend first. See [docs/calls.md](docs/calls.md).


## Objects and separate translation units (0.7)

```sh
cargo run --offline -- object examples/link-start.s build/start.o --profile rtl-scalar-core-test
cargo run --offline -- object examples/link-multiply.s build/multiply.o --profile rtl-scalar-core-test
cargo run --offline -- symbols build/start.o
cargo run --offline -- link build/multiply.o build/start.o -o build/linked.elf --entry start
cargo run --offline -- run build/linked.elf
# r8=42
cargo run --offline -- compile-units kernel build/units.elf examples/units-main.c examples/units-leaf.c examples/units-mix.rs --profile rtl-scalar-core-test
cargo run --offline -- run build/units.elf --arg 6 --arg 7
# r8=72; C -> Rust -> C, shared globals initialized once
make check-linkage
```

Code objects have one text section, scoped local labels, strong `.global` exports,
`.extern` imports, and signed branch18/check12 relocations based on bundle end.
They bind the exact ISA and machine-profile fingerprints. ELF offsets/addends are
bytes; assembly symbol expressions and the link map use syllables. The linker
rejects incompatible profiles, malformed metadata, duplicate/unresolved symbols,
range overflow and invalid bundle targets, then independently verifies the final
code's timing/resources. There is no implicit padding, halt or pipeline drain
between objects. `--entry SYMBOL` inserts one branch at the fixed executable entry
zero. Without it, the first object starts execution. The `.map` sidecar is
informational; the normal executable loader always verifies again.

`compile-units ENTRY output.elf input.c helper.rs more.ll [--profile NAME]
[--inline]` runs each compatibility frontend separately, checks each input layout
and external signature, links modules through LLVM, then performs whole-program
code generation. Direct scalar calls are the default; `--inline` selects the old
inlining ABI. All units must supply the reachable definitions and supported
scalar types. Internal C/Rust names stay private, while cross-language exports
require unmangled, C-compatible signatures. The command emits `.s`, `.o`, `.map`
and `.elf`; the whole-program object exports `_start` and can be relinked with a
separate assembly boot object. Failed frontend/link/lowering/verification steps
preserve existing outputs, and per-invocation temporary files are removed.

This is separate source compilation plus whole-program LLVM linkage. Native
STRATA per-function object emission, a shared native return ABI, LLVM MC, archives,
data/pointer relocations and dynamic linking remain unfinished. The code-object
format intentionally accepts only its documented canonical layout. See
[docs/linkage.md](docs/linkage.md) for the contract and standalone backend command.


## Scalar division and remainder (0.8)

```sh
cargo run --offline -- compile-calls examples/division.c kernel build/division.elf --profile rtl-scalar-core-test
cargo run --offline -- run build/division.elf --arg 17 --arg 3
# r8=67
make check-arithmetic
```

The typed backend supports LLVM `udiv`, `urem`, `sdiv` and `srem` on its scalar
integer types. Remaining variable operations lower to fixed-iteration restoring
arithmetic using existing scalar instructions; each iteration consumes one input
bit, with explicit quotient/remainder sign correction. There is no hardware
divider or new opcode. Tests compare all four operations at 8/16/32/64 bits and
unsigned 1-bit cases; C and Rust frontends and resident/spilled live values are
covered. Rust divisors must be proven nonzero or supplied with a supported panic
implementation; this increment does not add Rust panic libraries.

Emitted sequences check zero divisors and signed quotient overflow through an
explicit invalid local load, producing the existing saved data fault. LLVM may
optimize away undefined operations before emission, so this does not promise
trapping for all source-language undefined behavior. Success-path timing is fixed
for a given emitted operation/width; broader constant-time or side-channel claims
are not established. The legacy Rust text bridge still has its original limited
operator set. See [docs/arithmetic.md](docs/arithmetic.md).


## Opt-in native calls (0.9)

```sh
make backend
cargo run --offline -- compile-native examples/memory_kernel.c kernel build/native.elf --profile rtl-scalar-core-test
cargo run --offline -- run build/native.elf --arg 128 --arg 10
# r8=388
cargo run --offline -- compile-units kernel build/native-units.elf examples/units-main.c examples/units-leaf.c examples/units-mix.rs --native-calls --profile rtl-scalar-core-test
make check-native
```

Native calls use b0, a checked frame saving caller SP/b0, and br.call/br.ret;
there is no continuation dispatcher. Eight branch registers are preserved across
host faults and exposed through bget/bset, debug and repair. Existing commands
retain their defaults and dispatch ABI. Native transfers are unguarded standalone
quiet bundles taking three core cycles. Branch preparation is not implemented.

The verifier derives every call target/continuation from relocated bytes and
checks every possible return edge. Native ELF STRATA02 stores the exact sets;
missing/extra/tampered metadata is rejected. Native-free ELF keeps STRATA01.
Instruction/profile fingerprints changed: rebuild earlier scheduled artifacts.
The loader always verifies anew. VerifiedProgram is an immutable checked library
container; existing word APIs remain verified adapters.

Runtime returns outside the legal continuation set raise a saved fetch fault.
This proves scheduling/target safety, not nesting or memory safety: replacing a
return with another legal continuation is outside the guarantee. Native image
export writes a complete `.targets.hex` bitmap plus code/metadata/profile
compatibility fingerprints. The trusted hardware host must load every bitmap
word before starting; code and bitmap writes are blocked while running/faulted.
No hardware authentication or untrusted-host protection is claimed.

Trace write IDs 0..63 denote scalar registers and 64..71 branch registers; CLI
CSV names them r0..r63/b0..b7. The fetched core exposes branch debug/repair ports.
The host-fed integer engine remains its previous subset. See
[docs/native-calls.md](docs/native-calls.md) for encoding and ABI details.


## Opt-in whole-function allocation (0.10)

```sh
cargo run --offline -- compile-native examples/memory_kernel.c kernel build/global.elf --profile rtl-scalar-core-test --regalloc global
cargo run --offline -- run build/global.elf --arg 128 --arg 10
# r8=388
cargo run --offline -- compile-units kernel build/global-units.elf examples/units-main.c examples/units-leaf.c examples/units-mix.rs --native-calls --regalloc global --profile rtl-scalar-core-test
make check-global
```

Typed commands and the standalone backend accept `--regalloc spill-all`,
`--regalloc block-local` or `--regalloc global`; `--spill-all` remains an alias.
Unknown, missing, conflicting and duplicate allocation options fail explicitly.
The default is still block-local, and native calls remain opt-in.

Global allocation computes SSA liveness across the whole CFG with PHI inputs on
predecessor edges. Deterministic interference coloring assigns r32..r59; pressure
and values live across real calls spill. Arguments and PHIs may now have register
homes. Parallel PHI transfers still capture every source into temporary frame
slots before writing destinations, preserving swaps/cycles and self-loop edges.
Scratch/ABI/branch registers remain outside the pool. There is no callee-saved,
coalescing, live-range splitting, rotating or modulo allocator.

`reports/global-test-report.json` compares all three strategies with independent
oracles; `reports/global-rtl-report.json` records complete register/branch/memory
and timing checks. Designated cross-block fixtures strictly reduce spills and
traffic; the 80-load pressure fixture shows equal results/traffic for block-local
and global. Measurements include boot code, exact arguments and profile; they
are not broad performance or physical FPGA claims. See
[docs/allocation.md](docs/allocation.md) for the algorithm and measured examples.

## Future improvements

[Optional external proof assistance](docs/external-proof-solver.md) describes the
planned `--proof-solver builtin|external` selection and reserved Cargo feature
`external-proof-solver`. The current implementation supports builtin only;
external requests must fail explicitly.
