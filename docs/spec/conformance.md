# Conformance, implementation gaps and next gates

## Specification versus implementation

The new baseline defines the entire architecture; the repository currently
implements an **experimental scalar subset**. New normative allocations are not
an excuse to enable unsupported bytes in an old loader. No compiler, engine,
profile or RTL fingerprint changes as part of this documentation release.

| Deliverable | Contract now specifies | Work still required in implementation |
|---|---|---|
| Encoding |163 class/opcode entries,typed variants,all fields/L forms,reservations | Extend independent decoders/assembler/disassembler; implement new architecture identity |
| Data/numerics |All integer/vector/FP/crypto/parsing algorithms and edge cases | Independent bit-exact models,known answers and full opcode evaluators |
| Scheduling |LEQ,physical rotation binding,writeback/resource calendars | Full verifier including rotation,all contexts,cache/DMA lifetimes |
| Memory |Local/shared/DRAM,DMA/atomic/tag/cache/ACT/SSB/mailbox ordering | Full memory hierarchy and asynchronous error/publication implementations |
| System |Privilege,trap bank/repair/eret,interrupts,four contexts | Instruction-level traps/interrupts,mode/CSR/thread models and RTL |
| ABI |Native/aggregate-by-reference,checked frames,loop preservation | Full ABI frontend/runtime lowering; legacy subset remains separately supported |
| Loading |STRATA04,proof/profile/code identities,staging and epoch protocol | Canonical encoder/loader,installer,permissions and stale-context rejection |
| Compiler |Correctness/profiling/IR/install-scheduling obligations | Full backend,vectorization/rotation/global placement and IR serialization |
| Hardware |Explicit full throughput/memory/writeback resources | Full8-slot RTL,SRAM mapping,AXI,multicore,synthesis then selected board |

The proposed full reference profile is a resource/timing target, not evidence
that a chosen FPGA fits it. In particular gather throughput,FP rounding,shadow
trap banks,multipumped DMA/commit service and all writeback ports require actual
resource and timing measurements. If infeasible, choose a distinct profile and
reschedule; architectural semantics remain unchanged.

## Mechanical specification gate

`make check-spec` checks catalog shape, unique encodings,per-class capacity,
format/feature/type/mode references,old common opcode preservation,both PDF
words,reference capacities,document links/source-section ledger,generated opcode
index,guard/extension rules and independent dot scheduling. Mutation tests must
reject duplicate opcodes,unknown formats,invalid opcode width,missing semantics
and wrong profile identity. The check is offline and uses no compiler or RTL
schedule as a source of truth. It does **not** prove ISA implementation or that
all prose is free of defects. Review-found defects require an explicit spec fix.

## Required executable conformance evidence

1. Decode/encode every legal family/type/mode and malformed/reserved case;
   zero/max operands,extensions,maximum bundles,both published words,positive/
   negative relocation bounds,extension/interior targets and wrong-architecture files.
2. Every result's earliest read/forbidden early read,scalar/vector/predicate/
   branch/LC/EC/RRB ports,post destinations,in-flight rotation destinations,
   complementary guard/reduction proofs and counterexample joins.
3. Preparation at3/4/5 cycles,consecutive/overwritten/stale requests,duplicate
   destinations,fast handoff,false guards,buffer replacement/retry and fetch-bank
   boundaries. Full-loop-buffer misses must preserve issue timing.
4. Bit-exact integer and FP tests:NaN classes,±0,subnormal transitions,rounding
   ties,overflow/underflow,FMA,double-product dot order,conversion endpoints,
   all reduction trees and every approximation output against an independent oracle.
   Crypto needs AES/SHA/CRC known answers and endian-sensitive packing tests.
5. ACT partial overlap/eviction/physical identity,address-mismatched ld.c,poison
   suppression,SSB16-entry forwarding/abort/commit,complementary commit/abort,
   pending commit faults and exactly16-cycle publication/drain.
6. DMA zero/max/overlap,negative2D stride,list errors and partial global writes,
   lease conflicts,tag generations,late completion,cache dirty/pin/LRU/RR/flush
   errors,concurrent fills and all ownership/mailbox protocols.
7. Wait early/exact/late responses,F/T budgets,interrupted original deadlines,
   suspended errors,double faults,repair/retry,skips and remaining bubble/nop
   restoration. No retry may duplicate an irreversible external request.
8. Fixed-interleave phase/ceil distances,idle slots,switch-on-wait wake order,
   four-context writeback calendars,mode changes,shared local ACT visibility and
   two-core synchronized/racy executions with explicit fabric replay.
9. Tampered/stale code/metadata/proofs/profile/bitmap,full zero bitmap reload,
   overlays/ifetch before verification,pending returns/PCs during replacement,
   forged legal/illegal returns and generation reuse.
10. C/Rust differential defined-behavior programs across scheduling/allocation
    strategies,nested rotating loops/calls,zero trips,tails,stack exhaustion,
    profiles unlike training data and conservative fallbacks. Dot/matrix/parser/
    AES/CRC/DMA/pointer-chasing workloads complete the end-to-end set.

For each implemented instruction feature run independent model differential
tests,negative verifier programs and resource-bound checks before exposing it in
a profile. Add RTL only after software agreement; RTL compares all state,memory,
issue/writeback/fault traces and external replay schedules,not merely result r8.
Refresh synthesis for every RTL resource change: no latches/unresolved cells,
explicit memory ports,measured area/timing. Power,physical fit/Fmax and board
execution are separate later evidence. No simulation-only “FPGA demonstration.”

## Delivery order from this baseline

1. Review/check the complete contract and catalog as the foundation. This release
   completes the specification work; implementation-conformance remains open.
2. Add `strata64-v1` decoding and verified-program identity without changing old
   defaults; implement basic scalar deltas and full physical state in both engines.
3. Implement remaining families in paired model/verifier increments: integer/
   vector/FP numerics; speculation/rotation; DMA/cache/global/mailboxes; traps/
   threads/code staging. Each increment has its own explicit subset profile and
   checks the cross-feature interactions already specified here.
4. Bring runtime/backend lowering to the same profiles, then full portable RTL,
   multicore and synthesis characterization. Advance measured hardware profiles
   without weakening the fixed-timing contract.
5. Freeze a binary compatibility release only after every required instruction
   and cross-feature gate passes. Board selection/bring-up follows resource data.

Do not resume optional scalar compiler optimization before the architecture
foundation is accepted. Existing compiler work remains useful regression evidence,
but does not substitute for the full architecture's implementation gates.
