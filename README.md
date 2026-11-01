# STRATA-64 experimental implementation

Version 0.3 provides a working scalar software platform and a fetched scalar RTL core. **The complete ISA, LLVM backend, runtime, multicore platform and FPGA integration remain unfinished.** See [STATUS.md](STATUS.md) for the full feature matrix.

## What works

- Dependency-free Rust assembler/disassembler, ELF64 containers and verified loading.
- Binary control-flow timing/resource verification, including future writeback reservations and target feature checks.
- A cycle/event simulator and an **independently evaluated interpreter** covering all 48 enabled scalar instructions: arithmetic, local memory, poison, ACT, SSB, async reads and timed waits.
- Restricted C/Rust `no_std` compilation through installed host frontends and a checked LLVM-text bridge, local list scheduling and PHI edge copies.
- A fetched **2M/2I/1B scalar core** with synchronous banked instruction SRAM, local memory, 3-/4-cycle multiply pipelines, predicates, branches and terminal faults. The earlier host-fed integer issue engine remains a separate profile.
- Target-bound executables and verified hexadecimal loader images with manifest files.
- Architectural tests, independent integer oracles, RTL differential traces and reproducible synthesis scripts.

## Build and run

Requires Rust/Cargo, Python 3, Clang, Icarus Verilog, Verilator and Yosys on PATH. Cargo has no registry dependencies; builds and checks need no network access.

```sh
cargo build --offline
make demo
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

## Compiler limits

The bridge accepts one function returning `i64`, up to eight `i64` arguments, integer arithmetic/logic/shifts, comparisons, `i64` select, `i1` zero extension, branches and `i64` PHIs. Unsupported types and instructions fail explicitly. C examples use 64-bit `unsigned long` on the installed host; Rust examples use `u64` and `#![no_std]`.

There is no LLVM target backend, target data layout, C pointer/memory lowering, stack, call lowering, spilling, custom Rust target/core library or whole-program compilation. Host LLVM output is used only for the checked pointer-free integer subset. This is not a general C/Rust cross compiler.

## Validation and limits

`make check` runs Rust tests, both frontend/interpreter oracles, the earlier integer-engine tests, fetched-core differential/fault tests, the mathematical PDF dot-product audit, opcode consistency, formatting, Clippy and lint. Reports go to `build/` and packaged reports to `reports/`.

The fetched-core tests compare all registers, all 1 KiB of test local memory, every issue cycle/PC, and total cycles. They cover all instruction-bank alignments, early legal load use, mixed multiply latencies, host writes/start requests during execution, runtime faults and older-pipeline drain. A separate default-capacity run fills all 128 KiB of instruction SRAM and accesses the final 64-bit word of the 512 KiB local store. C and Rust compiled examples execute on fetched RTL.

The core synthesis script preserves full-size SRAM macros and checks synchronous read inference and absence of latches. Its word-level counts cannot be compared directly with the earlier integer engine's generic gate counts. Neither report establishes FPGA fit, LUT/DSP usage, clock frequency, power or board execution.


## Host-serviced faults (0.3)

The Rust library saves `Fault { pc, cause, reason, issue_cycle, ready_cycle }` after draining older fixed-latency effects. Inspect `machine.fault`, call `service_fault` with a trusted host callback, then `resume` using the identical executable words. `repair_register` clears poison and invalidates that register's ACT record. Context, outstanding async tags and open store-buffer epochs survive. The standalone CLI still reports a fault and exits; it is not an interactive handler runner.

The fetched RTL exposes `trap_ready`, saved fault PC/cause/cycle, register repair and `trap_resume`; existing stopped-state local-memory writes allow host repairs. Resume preserves registers and memory, whereas start/reset remains a destructive restart. Code writes while faulted are blocked. Handler servicing is outside modeled core time. These are host-serviced handlers, not instruction-level trap dispatch, privilege or interrupts. See [docs/faults.md](docs/faults.md).
