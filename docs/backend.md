# LLVM backend increment

Build an LLVM 22 C++ TargetMachine with a custom IR-to-STRATA emission pass. This first out-of-tree backend uses typed, verified LLVM IR, explicit little-endian 64-bit local pointers, aligned single-function frames and conservative stack spilling. Direct calls are force-inlined after recursion/indirect-call checks; this is not a general call ABI, SelectionDAG/GlobalISel port or MC object writer.

Supported initial scope: scalar i1/i8/i16/i32/i64 and local pointers; branches/PHIs; integer arithmetic/logic/compare/casts/select; constant allocas; typed load/store and GEP. Globals and memory intrinsics follow as tested. Variable division, floating/vector, atomic/EH, dynamic alloca, general external calls and custom Rust target libraries must fail explicitly rather than fall back to host behavior.

r7 is the 32-byte-aligned frame pointer/stack pointer, initialized below the selected local-memory capacity. All persistent SSA values get eight-byte frame slots; PHIs stage parallel edge copies in separate slots. Scratch registers are caller-local since all supported calls inline. Arguments enter in r8..r15 and return in r8. Frame and global bounds must be checked against local capacity. Frame reservation is an ABI obligation for callers providing pointers; this is not a memory-safe compiler.

The legacy Rust text bridge remains available. The new compile-llvm command explicitly chooses the C++ backend. Compiler output is assembled and independently timing/feature verified before ELF emission. No scheduled instruction may silently acquire extra stalls.
