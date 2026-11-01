# Scalar software division and remainder

Version 0.8's typed backend supports LLVM unsigned/signed division and remainder
on its integer widths (i1/i8/i16/i32/i64). Ordinary C `/` and `%` therefore work
when they lower to supported scalar IR. This is code generation over existing
ISA instructions, with unchanged machine profiles and RTL. The legacy text
compiler remains limited to its previous operators.

## Numerical and timing contract

For operations remaining after LLVM preparation, canonical low-bit operands are
converted to unsigned magnitudes when necessary. A restoring loop consumes one
input bit per iteration, tracks a trial remainder, conditionally subtracts the
divisor and appends the quotient bit. There are exactly N iterations for an
N-bit operation. Quotients truncate toward zero; a signed remainder has the
dividend's sign. Results are masked to the IR width. Magnitudes represent the
signed minimum without host signed overflow; the implementation uses unsigned
arithmetic in the compiler and wrapping target arithmetic.

Scratch registers remain outside r32..r59; values live over division retain
their usual allocated register or frame slot. Generated loops, guards and fault
paths undergo normal binary verification and, for objects, normal relocation.
There is no hidden runtime call or target-dependent division latency. This is a
conservative scalar lowering, not a reciprocal/magic-number optimization pass.
LLVM may still eliminate constant/trivial operations before target emission.

Nonzero, non-overflow executions of the same emitted operation/width have a
fixed instruction schedule and loop trip count. Failure paths differ. This is
not a proof about source control flow, other memory operations, isolation or
all side channels. No hardware divide pipeline or new ISA latency is claimed.

## Failure boundary

Emitted sequences check a zero divisor for all four operators. Signed quotient
division also checks minimum/-1 overflow. They branch to an explicit invalid
aligned local load at address -8, using the existing `Cause::Data` saved-fault
mechanism. Saved PC identifies that generated load, not an original source
instruction; earlier effects drain as usual. No arithmetic exception code or
instruction-level handler was invented. A fault is not a successful arithmetic
return; no recovery-to-a-corrected-division interface is provided by this helper.

The generated signed remainder sequence produces zero for minimum/-1. Other
defined input cases follow truncation/dividend-sign rules. Source-language or
LLVM undefined/poison behavior may already be transformed before this emission
stage; checks here do not guarantee that every undefined source expression
traps. General Rust division can introduce panic calls; users need nonzero/
non-overflow facts or a separately supported panic runtime. The included Rust
example forces an odd unsigned divisor and needs no panic implementation.

## Evidence

`make check-arithmetic` runs 760 independent integer-oracle comparisons, ten
CLI fault executions, eighteen fetched-RTL normal programs and a Rust test of
five fault cases. Normal RTL comparisons cover every register, every local byte
including frames, issue PC/cycles and total cycles. Fault comparisons cover
saved cause/PC/issue/drain cycles and all registers/local bytes across both
evaluators and RTL. The reports record per-operation widths, code bytes and
cycles. These are scalar model/RTL measurements, not physical FPGA performance.
