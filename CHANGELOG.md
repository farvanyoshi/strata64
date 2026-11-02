# Changes

## 0.12.0 — 2026-11-02

- Split final counted-loop exits from back-edges so exit-PHI copies occur only on exit and final header transfers are skipped.
- Retain `--loop-exits staged|split` in typed commands and standalone emission; default to split after conformance/full-suite gates. No-exit-PHI loops retain staged lowering.
- Compare all allocators, native/nested/recursive calls, PHI cycles, pressure, borrowed objects and division/remainder loops across independent models and fetched RTL.
- Keep baseline/prepared-only executable bytes, ABI defaults, frame sizes, ISA/profile fingerprints and RTL unchanged. Publish measured improvements and residual regressions.

## 0.11.0 — 2026-11-02

- Add prepared branch/call/return timing, eight actual target buffers, independent synchronous preparation read paths and precise preparation faults.
- Add LC, counted branches and a banked 128-syllable tagged instruction buffer; retain correct miss/large-loop execution and host repair/retry state.
- Add LLVM counted-loop proofs, nested/call counter preservation, exit-PHI staging, allocation-aware trip-count lifetimes and preparation placement after allocation.
- Default typed/backend control flow to `all`, retaining baseline/prepared/counted modes. Native calls remain opt-in, allocation remains block-local and the legacy text bridge is unchanged.
- Add Prep40 relocations and canonical STRATA03 metadata. Independently verify standalone/driver output and re-emit baseline after unsafe or oversized optimization.
- Publish four-mode measurements including regressions, exact software/RTL state/timing comparisons and coarse synthesis checks. Physical FPGA execution, fit, frequency and power remain unmeasured.

## 0.6.0 — 2026-11-01

- Add compile-calls and standalone --calls for real direct scalar calls, checked per-call frames and explicit continuation dispatch over existing branches. Preserve inline mode.
- Spill caller values live across calls; isolate dynamic stack from arena memory and initialize globals only once. Support bounded recursion, narrow/pointer returns, zero to eight scalar arguments and host retry within callees.
- Validate software/RTL call and stack-overflow contexts; reject unsupported indirect/external/musttail calls. Native call opcodes and object linkage remain future work.


## 0.5.0 — 2026-11-01

- Allocate block-local SSA intervals in r32..r59 with safe last-use reuse; preserve conservative spilling for PHIs, cross-block values and register pressure.
- Retain standalone --spill-all lowering and report strategy/home/spill counts in assembly headers.
- Add strategy/engine oracle comparisons, seeded dataflow graphs, distinct pressure values, self-loop PHIs and per-input performance measurements.
- General call ABI and global register allocation remain unfinished.


## 0.4.0 — 2026-11-01

- Add registered LLVM 22 C++ TargetMachine prototype and typed scalar IR assembly emission, with checked local layout, globals, stack spilling, PHI edges, loads/stores/GEP, narrow integer semantics and forced direct-call inlining.
- Add explicit compile-llvm CLI; retain the legacy text bridge.
- Add local arena and memory helper header, driven by final frame/global layout queries.
- Validate typed compiler/runtime output in independent models and fetched RTL; reject unsupported IR without partial assembly.
- Full MachineInstr/MC integration, a general call ABI and native Clang/Rust targets remain unfinished.


## 0.3.0 — 2026-11-01

- Initialize Git, baseline v0.2 and commit tested fault milestones separately.
- Add saved PC/cause/cycles, fixed-latency drain, trusted host service and exact-bundle retry to both evaluators. Preserve tags, ACT, SSB and context; reject replacement executable bytes.
- Add RTL saved trap state, metadata-safe register repair, and preserved-context resume. Block code writes during a saved trap.
- Compare software/RTL trap boundaries with loads and multiply pipelines; test async/SSB preservation and prior commit drain in software.
- Bump software semantics revision to 3; rebuild older executables. ISA-dispatched handlers and interrupts are not implemented.


## 0.2.0 — 2026-11-01

- Added an independent Rust interpreter for all 48 enabled scalar instructions. Cross-checks now cover architectural values, poison/predicates, memory, issue timing and counters.
- Replaced `run --functional`'s per-bundle drain approximation with that interpreter. `Config.functional` was removed; library callers use `interpreter::Interpreter` instead.
- Fixed buffered-store ACT invalidation: an overlapping buffered store now makes an earlier `ld.c` reload through forwarding. Software semantics revision 2 invalidates older compatibility fingerprints.
- Added `strata_scalar_core` with synchronous instruction fetch across row boundaries, local loads/stores, separate low/high multiply pipelines and terminal issue-fault draining.
- Added default and reduced-capacity scalar-core profiles. Assembler/compiler profile flags, ELF target IDs and fingerprints, exact target verification, and hardware-image export now reject unsupported programs before loading.
- Added `interpret`, `image`, `machine PROFILE`, and raw local-memory dumps to the CLI. Interpreter traces contain issue events; cycle-model traces also contain writeback events.
- Added coarse full-capacity synthesis and differential tests that run compiled C/Rust kernels through the RTL host-loading and instruction-fetch path.

The full LLVM backend, vector/FP execution, runtime, DMA/cache/async hardware, threads/multicore, saved exception/restart contexts and FPGA board integration remain unfinished. See STATUS.md.
