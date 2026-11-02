# Experimental scalar architecture 0.1

The completed full-architecture design is [specification 1.0](spec/README.md).
This document remains the historical compatibility contract of the implemented
scalar prototype, not an incomplete replacement for the full baseline.

This contract applies only to `reference-scalar` and its `rtl-i1`, `rtl-scalar-core`, and reduced-capacity `rtl-scalar-core-test` subsets. It is not the complete normative supplement for the PDF. Binary compatibility remains experimental. `isa/scalar.tsv` is the authoritative opcode/latency/format inventory; the software profile is `profiles/reference-scalar.json`. Generated RTL constants are checked against that table.

## Retained PDF rules

32-bit syllables use S[31], class[30:28], guard[27:24], opcode[23:18], rd[17:12], ra[11:6], rb[5:0]. M/I/F/X/B classes are 0/1/2/3/4; class 5 is an immediate extension. S ends a bundle, including when set on its final extension. Maximum 12 syllables and slot budgets 2/2/2/1/1. Operations read one snapshot; classes are sorted; destinations cannot overlap except even/odd predicate guards known to be mutually exclusive. No hidden hazard detection is required for verified programs.

L holds 28 payload bits. One or two L syllables extend imm6 to signed 34 or 62 bits, low extension first. Other formats reject L. Materialize larger constants in parts. Branch offsets are signed 18-bit syllable offsets from the end of their containing bundle. Both published hexadecimal examples are regression tests.

Issue at cycle n writes at the end of n+L-1, visible at the start of n+L. The event model labels completion by that visible cycle. LEQ reads are checked on every reachable control-flow path. In-flight destination reuse is conservatively rejected. Off predicates consume slots, write nothing, and are conservatively considered potentially on during verification.

## Explicit choices and deviations

- Little endian; 64-bit wrapping integer results; shifts mask counts to six bits. r0 is zero and discards writes; p0 is true. No rotating registers or general special-register access exist in this subset; bget/bset provide the native branch-register access described in native-calls.md.
- Integer comparisons encode the even destination predicate directly in rd, with its odd partner implicit. This differs from the PDF's unfinished pair-index/compare-mode proposal. Only normal eq/lt/ltu comparisons are implemented. Poisoned compares clear both predicates. Only compares write predicates, so each even/odd pair is always mutually exclusive, though not necessarily complementary.
- `chk.s` and `chk.a` retain rd and use signed low 12-bit displacements, rather than the general branch displacement. The PDF does not give an encodable register-plus-target format.
- `halt` is an added bare-metal termination instruction. It requires no pending register/predicate writes, open SSB epoch, commit, or live async tag. It consumes one cycle. Native br.call/br.ret are now enabled in reference/fetched-core profiles, with quiet-point and legal-continuation checks; arbitrary indirect branches remain unsupported. The legacy dispatcher ABI remains available.
- `nop.n k` consumes exactly k total cycles, including its issue cycle. Taken direct/check branches consume three total cycles (two bubbles). Supplement v0.11 adds explicit prepared transfers and counted loops; ordinary direct/check transfers retain this timing.
- `ld.lsd` loads 8 bytes; `ld.lsw` sign extends 4 bytes; `ld.lsb.u` zero extends one byte. Stores take their low 8/4/1 bytes. Alignment equals width. Post-increment addressing is not implemented. Out-of-range/unaligned ordinary accesses fault; `ld.s` produces poisoned zero on these faults. A poisoned address always faults, including for `ld.s`.
- Ordinary non-speculative stores fault on poisoned data. Arithmetic propagates poison. A successful load clears poison. Writes to a register invalidate its prior ACT identity, except `ld.c`. ACT records a local speculative load's register, address, and width; ordinary stores and buffered stores invalidate all overlapping byte ranges when they become visible to the issuing core; commit publication invalidates again, including ACT entries created after buffering. The 33rd record evicts the oldest. `chk.a` does not consume the record; matching `ld.c` is a no-op with the same reserved readiness latency as a miss/reload.
- SSB stores append after one cycle; loads overlay buffered bytes in issue order. One 16-entry epoch is supported. `sabort` drops it. `scommit` snapshots and clears it, then publishes the stores atomically in issue order after exactly 16 cycles. No other memory operation may issue until publication; integer operations may run. Ordinary stores inside an open epoch are rejected. This is a defined experimental commit model, not a claim that full-width hardware implements it or that interrupts drain within six cycles.
- Same-bundle overlapping local accesses fault if either is a store. All issue checks precede effects, so the bundle is cancelled atomically on issue-time faults. Earlier issued fixed-latency effects drain before a host-serviced handler may repair context and retry; instruction-level handlers and interrupts are unimplemented.
- Each `ldg.async` snapshots one aligned global 64-bit value at issue and assigns its configured completion cycle. Tags t0..t15 must be unguarded, single-use, and consumed by `ldg.wait`. The model has 32 MiB of global storage and no separate DRAM/shared hierarchy. There are no global writes or atomics. This is a test completion model, not a bus protocol.
- Mode F wait duration is max(1, completion_cycle - wait_issue_cycle). Mode T waits always consume W>=1 cycles from wait issue (a configured zero budget is normalized to one). If the completion would miss this deadline, the wait faults before making architectural changes. `fence` has no writes to drain in this read-only global profile and takes one cycle in F or W in T. The independent functional interpreter retains the same wall clock for waits and SSB publication, while applying register results at bundle boundaries. Verified programs cannot read an unready register, so this simplification preserves successful execution results and issue traces without sharing register-pipeline evaluation code.
- `crc32c` is a raw CRC-32C update over eight little-endian bytes, without implicit initial/final complement. `hmix` follows the PDF's 128-bit product/xor. Carryless multiply, pext/pdep follow low-bit-first polynomial/mask order. `varint.d` reads little-endian `{rb:ra}`, accepts unsigned LEB128 up to ten bytes, and faults on overflow/incomplete input. Poison is propagated; these operations run at the table's fixed latency.
- FMA's published code exists for codec testing only and is rejected by the scalar verifier. There is no implemented FP/approximation contract yet.

## Verifier and executable format

The verifier decodes all bytes, even unreachable code, for structure/targets; reachable code is analyzed by a finite worklist. Readiness counters and future writeback reservations join by maximum. SSB occupancy joins by maximum; async tag lifetimes must agree exactly at joins. Branch bubbles are ignored in this conservative analysis. It can reject valid schedules rather than accepting unproved ones. It limits analysis work to one million visits and code to 128 KiB. There are eight unified scalar/predicate writeback reservations per cycle. It does not verify memory safety or termination.

ELF64 uses a private experimental e_machine 0xff64 and a single executable PT_LOAD. The baseline STRATA01 format places code at offset 4096; extended formats use the page-aligned offset after their metadata. Entry is syllable zero. Metadata `STRATA01` at offset 120 stores an FNV-1a fingerprint of the opcode table and software profile at offset 128. The loader accepts only the exact canonical layout, rejects unknown metadata/size/profile mismatches, and reruns the verifier before execution. The fingerprint is a compatibility identifier, not a security signature. There is no persisted verification certificate to trust or executable staging yet. Offset 136 holds the selected target ID (0 reference, 1 integer engine, 2 full-size scalar core, 3 reduced-capacity scalar core); offset 144 holds its descriptor fingerprint. Reference files use zeros for these two fields. Non-reference descriptors must match exactly, and every target's instruction allowlist and code capacity are checked after decoding, even in unreachable code. For native-free STRATA01 files, unknown nonzero metadata from offset 152 onward is rejected. Native-only instructions require STRATA02; prepared/counted instructions require STRATA03 as defined in prepared-control.md. The CLI sizes local memory according to the bound profile. Semantics revision 3 fixed buffered-store ACT invalidation; revision 4 adds native calls/branch state, revision 5 preparation, and revision 6 LC/buffering. Changed compatibility fingerprints require rebuilding older scheduled files.

The ABI bridge maps arguments to r8..r15 and return to r8, SSA values to r16..r59, PHI-copy temporaries to r1..r7, and scratch constants to r60..r63. This describes the legacy pointer-free bridge. The typed backend reserves r7 for frames and supports the optional checked direct-call ABI documented in calls.md. All assembly numeric addresses are local offsets unless explicitly used by `ldg.async`. Register initialization is zero except p0. The software CLI can set argument registers before execution; the current hardware debug register port is read-only. Hardware boot code must materialize its arguments and initialize any local memory it will read.

## RTL boundary

`strata_i1` implements only the opcode list in `profiles/rtl-i1.json`, two I slots and one B slot, plus their immediate extensions. Host supplies a verified complete bundle for the current syllable PC, stable while issue_ready is low. Registers read asynchronously and write at the active clock edge. The engine inserts its own branch and nop bubbles. The cycle counter advances only during issue/bubbles; any host starvation is outside the modeled execution contract. There is no instruction store, memory subsystem, loader, reset synchronizer, clock constraint or AXI interface. The software verifier is not implemented in RTL. Invalid opcodes cause a terminal fault, not a handler.


`strata_scalar_core` provides synchronous banked instruction fetch, ordinary local memory, multicycle multiply/writeback, and terminal fault draining. It implements 2M/2I/1B and retains the reference latencies for its supported operations. It does not implement async/speculation hardware, X/F units or threads. See [scalar-core.md](scalar-core.md) for its loader protocol, pipeline timing, test profile, synthesis limits and debug interfaces.

## Independent interpreter boundary

`interpreter.rs` has its own state and evaluator and does not call `sim.rs`. It shares binary decoding and static verification. Scalar numerical algorithms and byte assembly are independently implemented; tests compare successful programs' registers, predicates, poison, local bytes, issue PCs/cycles and counters. The interpreter retains explicit SSB publication timing because `chk.a` can observe invalidation while integer/control operations run during commit. The old per-bundle drain mode was removed for this reason.

Both software engines now cancel the failed bundle, drain earlier fixed-latency effects, save a fault record and admit host service before exact retry. The RTL scalar core implements the same host-serviced boundary for local scalar instructions. Cross-model trap regressions cover loads and low/high multiplies; software-only tests cover preserved async tags and speculative-store state. ISA-dispatched handlers and interrupts remain unfinished. See faults.md.


## Relocatable code boundary

The executable layout and instruction/profile fingerprints are unchanged by the
version-1 code-object ABI. Canonical ET_REL files carry one `.text`, symbol/string
and RELA tables, exact profile metadata and no persisted verification approval.
Objects can be structurally valid while unsafe to execute; only final linking
resolves all edges and runs timing/resource verification. Numeric branches stay
within their object, while symbolic branch/check relocations use containing
bundle end as PC base. Byte units in ELF are converted explicitly to syllables.
See linkage.md for the exact supported format and source-unit linkage boundary.


## Native calls and allocation supplement

Version 0.9 adds I21/I22 bget/bset and B5/B6 br.call/br.ret, eight branch registers,
three-cycle unprepared transfers, closed-resource quiet points, Call18 objects,
canonical decoded-byte return sets and saved fetch faults for illegal returns.
STRATA02 executable code begins at a page-aligned offset after its variable
metadata, while native-free STRATA01 retains its old layout. See native-calls.md;
its native format supersedes the native-free ELF description above where needed.

Version 0.10 optionally colors whole-function SSA lifetimes in static r32..r59,
including PHI edges, and spills values live across real calls. Neither compiler
optimization changes the instruction timing contract. Both new compiler paths
remain opt-in for ABI/allocation. Version 0.11 enables prepared/counted control by default, with selectable baseline lowering. Protected nesting, rotation, general MC objects and the complete ISA remain unfinished. See allocation.md.

The v0.11 control/loading supplement is normative for preparation, LC, STRATA03,
return legality and fetch-state behavior. See prepared-control.md and control-flow.md.
