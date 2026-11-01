# STRATA-64 experimental implementation

Version 0.6 provides a working scalar software platform and a fetched scalar RTL core. **The complete ISA, production LLVM backend, runtime, multicore platform and FPGA integration remain unfinished.** See [STATUS.md](STATUS.md) for the full feature matrix.

## What works

- Dependency-free Rust assembler/disassembler, ELF64 containers and verified loading.
- Binary control-flow timing/resource verification, including future writeback reservations and target feature checks.
- A cycle/event simulator and an **independently evaluated interpreter** covering all 48 enabled scalar instructions: arithmetic, local memory, poison, ACT, SSB, async reads and timed waits.
- A C++ LLVM 22 `TargetMachine` prototype with typed IR validation, scalar local-memory lowering, aligned frames/spills, PHI edges and forced direct-call inlining. The legacy Rust text bridge remains available.
- Initial local arena and memory-copy/fill/move runtime support. Both C and Rust memory kernels execute on the scalar models and fetched RTL.
- A fetched **2M/2I/1B scalar core** with synchronous banked instruction SRAM, local memory, 3-/4-cycle multiply pipelines, predicates, branches and terminal faults. The earlier host-fed integer issue engine remains a separate profile.
- Target-bound executables and verified hexadecimal loader images with manifest files.
- Architectural tests, independent integer oracles, RTL differential traces and reproducible synthesis scripts.

## Build and run

Requires Rust/Cargo, Python 3, Clang, Icarus Verilog, Verilator and Yosys on PATH. The new backend also requires clang++, LLVM 22 development headers and the LLVM 22 shared library. Cargo has no registry dependencies. Once these prerequisites are available, builds and checks need no network access.

```sh
cargo build --offline
make demo
make backend     # compile C++ LLVM target driver
make check-llvm  # typed frontend/runtime and fetched-RTL tests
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

`profile` reports execution counters, not the future compiler's PGO format. `link` concatenates assembly sources and resolves labels; it is not an object linker. `schedule` remains an alias for the restricted compiler pipeline, not the planned portable STRATA-IR installer.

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

`compile-llvm` accepts `.c`, `.rs` and verified textual `.ll`. C uses Clang's RV64 compatibility frontend to obtain scalar LP64 IR; Rust uses the installed host frontend with compatible scalar layout. The backend checks supported memory-type sizes/alignments and selects its own STRATA data layout. This does not install native STRATA Clang/rustc targets. Unsupported IR fails explicitly. Direct calls must inline; recursion, indirect/external calls, vector/FP, division, atomics/EH and dynamic allocas remain unsupported. The registered TargetMachine is built into our driver; stock `llc` is unchanged. There is no MC object writer or general call ABI yet.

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

These are real direct calls in a software ABI over existing branch instructions. Native b-register call/return opcodes, indirect/external/variadic/aggregate/exceptional/musttail calls, MC/object linkage and verified call nesting remain unfinished. Return dispatch is linear in the number of call sites. `cargo test` includes call-frame tests requiring the built backend and Icarus; `make check` builds the backend first. See [docs/calls.md](docs/calls.md).
