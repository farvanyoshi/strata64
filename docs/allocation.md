# Whole-function allocation contract

Version 0.10 adds an opt-in `--regalloc global` to typed compilation and the
standalone backend. `spill-all` and `block-local` are independent baselines;
block-local remains default. `--spill-all` aliases the explicit spill strategy;
missing/unknown/duplicate/conflicting allocation options are errors. Allocation
works with inline, dispatcher and native-call modes and linked LLVM units.

## Algorithm

Candidates are scalar arguments and nonvoid SSA instructions in deterministic
argument/block/instruction order. Compute block use/def sets, excluding PHI
operands from ordinary block uses. Fixed-point live-out unions successor live-in
and the matching PHI incoming operands on each predecessor edge. Live-in is the
block uses plus live-out minus block definitions. Entry arguments are definitions.

Walk each block backward from live-out. Add interference between each definition
and all values live afterward, remove the definition, then add ordinary operand
uses. PHI inputs remain edge uses. Entry arguments interfere with one another.
This accounts for dead-but-emitted definitions as well as loops and PHI cycles.
A definition may reuse a dying operand's home because lowering materializes all
operands into scratch before placing the result.

At a real call, all live-after values except its result are forced to spill. This
includes arguments and PHIs and applies across branches and back-edges. Intrinsics
and reserved layout queries expanded through disjoint scratch do not clobber the
home pool. Native bootstrap/prologue/return code uses registers outside that pool.

Color candidates by descending interference degree, breaking ties by their stable
source-order IDs. Choose the lowest unoccupied r32..r59; uncolorable or call-live
values get frame slots. Pointer/container iteration order never decides colors.
Frames retain their existing alignment, capacity checks, objects and saved ABI
state. Colored arguments move directly from ABI registers to their homes.

PHI edges first capture **all** incoming values in frame temporaries. Only then
reload and write each PHI's home or spill. This preserves simultaneous transfers,
including swaps, longer cycles and self-loop edges. Temporaries remain even for
colored PHIs; their memory traffic is deliberately retained in this first global
allocator. No coalescing, splitting, callee-saved allocation, modulo scheduling or
rotation is implemented. The pool is static in the current nonrotating profiles.

## Validation and measurements

`make check-global` compares three strategies in both evaluators with independent
integer/visible-memory oracles, then executes every fixture/strategy on fetched
RTL. Coverage includes diamonds/joins, irreducible CFGs, self/parallel PHIs, nested
loops, call-live/loop spills, dead volatile results, pressure, division and seeded
control flow. Recompilation must reproduce exact assembly/executable bytes.
Compiler-private frame/scratch state can differ between strategies; each emitted
executable must individually match every RTL register and memory byte.

Designated cross-block fixtures require strictly fewer spills and less traffic.
Reports retain non-improvements: the 80-load fixture currently has equal traffic
and cycles under global and block-local allocation. Reported compile time, code/
frame bytes, traffic and cycles are fixture measurements. Slot utilization means
issued instructions, including predicated-off operations and nops, divided by
core cycles times the reference slot budget. It is not useful-work efficiency or
a physical FPGA throughput/power measurement.
