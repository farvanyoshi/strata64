# Architecture baseline: review summary

The PDF has been reread and its missing encoding/behavior decisions supplied.
The baseline covers the complete proposed architecture while preserving a clear
boundary around the existing scalar prototype. The full implementation is still
unfinished. [Reading index](README.md), [decision ledger](decisions.md) and
[implementation gates](conformance.md) provide detail and rationale.

## What is now decided

- **Encoding:**163 opcode entries,52 operand formats,typed vector descriptors,
  extension/reserved-bit rules,implicit operands and destination timing. Neither
  of the PDF's two literal encoding examples changes. No class exhausts64 slots.
- **Execution:**eight-slot reference mix,four contexts,core-cycle latency versus
  thread issue opportunities,explicit writeback/service budgets,physical binding
  of rotating destinations,branch preparation and loop-buffer behavior.
- **Numerics:**exact wrapping integers,all load widths,bitfields,predicates,
  float/NaN/subnormal/rounding behavior,conversion endpoints,balanced reductions,
  dot order,bit-exact approximations,AES/SHA/CRC and varints.
- **Memory:**local/shared/DRAM address spaces,global atomics/order,DMA byte/list/
  2D/overlap rules,ownership leases,tag reuse/errors,software-cache indexing/
  replacement/pinning/dirty writeback,ACT and speculative-store epochs.
- **System:**privilege/special registers,traps/interrupts/repair,wait deadlines,
  thread scheduling,mailboxes,frame/call/rotating ABI,verified executable staging,
  code replacement,return/control metadata and exact artifact binding.
- **Acceptance:**source-section coverage,40 explicit retained/clarified/changed
  decisions,and executable conformance requirements for each subsequent subsystem.

## Important corrections and costs

1. **Drain is16 cycles,not six.** Fixed speculative-store commit determines the
   bound. External writes can fail later through tags and cannot be magically
   rolled back by retrying their waits.
2. **T mode has precise limits.** A wait uses its original start/deadline,including
   interruptions; secret-dependent control flow and shared races still matter.
3. **Post-increment was underspecified.** Compact scaled increments preserve the
   PDF's20-byte loop; load bases update at latency1,load data at3,so streaming
   iterations can actually issue each cycle.
4. **The dot example has boundaries.** Its N+22 microkernel count passes a
   stronger exact-integer rotation audit,but zero/tail handling and the completed
   ABI's rotating-state restoration add instructions. It is not a measured FPGA
   result or proof of sequential-float equivalence.
5. **Hardware costs are explicit.** Gather throughput,writeback paths,independent
   DMA/commit service,target buffers,trap register banks and wait completion ports
   need resources. A cheaper FPGA profile must publish different timing/resources
   and reschedule software.
6. **Full v1 has its own compatibility identity.** Existing scalar profiles,
   binaries,compiler defaults and RTL are untouched. The new full reference
   profile explicitly says it is unimplemented;STRATA04 cannot be mistaken for
   the old executable formats.

## What the checks establish

`make check-spec` validates inventory/capacity/field references,old allocations,
published words,displacement boundaries,negative catalog mutations,document
links and varied-lane dot schedules. It is a specification consistency gate,
not a claim of full simulation,compiler or hardware conformance. Existing scalar
regressions remain separate. The next implementation work starts from this
contract and expands both independent models and the verifier by explicit
feature profile before dependent compiler/RTL features.
