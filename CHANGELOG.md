# Changes

## 0.2.0 — 2026-11-01

- Added an independent Rust interpreter for all 48 enabled scalar instructions. Cross-checks now cover architectural values, poison/predicates, memory, issue timing and counters.
- Replaced `run --functional`'s per-bundle drain approximation with that interpreter. `Config.functional` was removed; library callers use `interpreter::Interpreter` instead.
- Fixed buffered-store ACT invalidation: an overlapping buffered store now makes an earlier `ld.c` reload through forwarding. Software semantics revision 2 invalidates older compatibility fingerprints.
- Added `strata_scalar_core` with synchronous instruction fetch across row boundaries, local loads/stores, separate low/high multiply pipelines and terminal issue-fault draining.
- Added default and reduced-capacity scalar-core profiles. Assembler/compiler profile flags, ELF target IDs and fingerprints, exact target verification, and hardware-image export now reject unsupported programs before loading.
- Added `interpret`, `image`, `machine PROFILE`, and raw local-memory dumps to the CLI. Interpreter traces contain issue events; cycle-model traces also contain writeback events.
- Added coarse full-capacity synthesis and differential tests that run compiled C/Rust kernels through the RTL host-loading and instruction-fetch path.

The full LLVM backend, vector/FP execution, runtime, DMA/cache/async hardware, threads/multicore, saved exception/restart contexts and FPGA board integration remain unfinished. See STATUS.md.
