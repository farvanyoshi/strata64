# Validation — 0.3.0

All ten acceptance stages passed; the complete platform is still unfinished.

- **49 Rust integration tests**: 28 architecture tests, nine independent-interpreter tests, four profile tests and eight fault-handling tests. These include deterministic randomized programs and 10,000 malformed binary inputs.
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
