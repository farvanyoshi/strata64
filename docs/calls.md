# Direct scalar call ABI increment

The optional compile-calls path emits real direct calls rather than force-inlining. It uses existing br instructions and a compiler-generated continuation dispatcher, not new/native call/return opcodes or arbitrary computed branches.

Arguments use r8..r15, result r8; r6 holds a continuation ID. r7 is a downward 32-byte-aligned stack/frame pointer. Each frame saves the caller's r7 and continuation at offsets 0 and 8 before argument/local slots. Return restores both, then branches to a dispatcher whose targets are all verified generated continuation labels; ID zero exits the program. Caller-local SSA values live across a call spill; values used only as arguments may remain resident until operand copies complete. Scratch and r32..r59 registers are caller-clobbered; predicates are recomputed from SSA values.

Reserve the upper half of local memory as stack, with the floor raised/aligned if globals require it. Prologues check available stack before changing r7. The layout query __strata_frame_base returns the reserved stack floor in this ABI, so arenas cannot allocate into future callee frames. Overflow faults through an explicit invalid local load, with caller stack state still intact. Globals initialize once at boot, not at recursive re-entry. General scalar direct recursion is bounded by this runtime stack check.

The verifier continues checking the emitted explicit CFG and timing. It does not prove call nesting, stack memory safety or return-token integrity against arbitrary C writes. Indirect/external/variadic/aggregate/exceptional/musttail calls remain rejected. This is not the final STRATA b-register call ISA, linker/relocation ABI or OS exception system.
