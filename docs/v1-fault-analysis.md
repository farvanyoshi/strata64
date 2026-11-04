# Architectural fault behavior in the V1 verifier

This is the fault-behavior subsection of Step 2. It describes conservative
verification transitions, not numerical instruction execution or runtime repair
authorization. The full-verifier gate stays closed.

## Static obligations and dynamic faults

Readiness, WAW/writeback capacity, quiet entries, tag allocation, cache exclusions,
leases and store epochs remain static obligations. Every active instruction is
checked even when an earlier operation is known to fault. In particular, a bad
address cannot hide a later early read, duplicate destination or reused tag.
The audit path performs these checks without publishing architectural effects.
[Static handler admission](v1-handler-policy.md) also precedes every dispatch and
known-fault shortcut: forbidden handler commands cannot use cancellation as
permission to execute. Ordinary dynamic faults still stop as DoubleFault.

Ordinary invalid addresses/alignment and other explicitly permitted issue-time
failures are dynamic outcomes. They are not turned into a requirement to prove
general memory safety. Unknown unsupported geometry, control mappings or
ownership still rejects with its proof obligation; faults cannot excuse it.
Required runtime checks remain visible in the checked analysis report.

An exhaustive opcode policy distinguishes local/global/address operations,
speculative access suppression, poison-rejecting control/parameter writes,
parsing, indirect target validation, waits and nontrapping arithmetic. False
guards do not fault. Integer overflow, floating-point exceptional values and
ordinary crypto/vector operations do not become invented arithmetic traps.
Poison propagates through arithmetic; comparisons use their defined zero/reduction
behavior. `ld.s/ld.sa` suppress access faults but still reject a poisoned base.
Nontrapping parsing helpers include the defined failure value zero in their
result ranges (`varint.len`: 0..10, `varint.elen`: 0..8). A helper's failure
cannot erase a predicate-controlled recovery path from scheduling analysis.

When operands are abstract, possible causes are conservatively overapproximated.
A known first fault stops later candidates in bundle syllable order. Unsupported
numeric proofs may retain extra possible outcomes; this analysis is not an exact
fault/cycle prediction engine. Reserved encoded fields remain decoder errors,
whereas supported dynamic special-register value/privilege failures are modeled
before effects. Native return and prepared-register target checks remain distinct.

## Cancellation, draining and recovery boundaries

Issue faults start from the pre-issue snapshot, cancelling all current bundle
changes, including register results, post-increments, preparations, counters,
requests and stores. Earlier fixed results and commit publication still drain.
Outstanding requests, leases, epochs and original wait identity remain in the
suspended bank. Handler execution uses the separate trap bank; a second fault
stops as DoubleFault rather than nesting another bank.

External errors are reported by the original wait/fence, not replayed as a new
command. F/T deadlines and already-latched outcomes survive suspension. Handler
cycles age requests, preparations and deadlines while preserving remaining
explicit nop/branch delay. Physical host service contributes no modeled time. A checked zero-time host
return is followed by one explicit resume-fetch cycle.
A cancelled/discarded request cannot be consumed by retrying its old suspended
wait. Recovery must use an independently authorized quiet alternate, and the
Step 3D resume contract remains required.

Zero-byte DMA still allocates a generation and requires a consuming wait. It
performs no address-range access, becomes successful at the first modeled
boundary and does not acquire external-error/deadline outcomes from absent
memory traffic. Parameter poison checks remain applicable.

## Evidence and remaining work

Production-driver tests exercise permitted dynamic faults, mandatory checks after
known faults, whole-bundle cancellation and fixed drain, false guards, suppressed
access versus poisoned bases, numeric nontrapping behavior, parsing/privilege
faults, zero-byte completion and discarded-wait retry rejection. Existing
independent boundary and integer/DMA oracles remain part of acceptance.
The helper-zero regression deliberately puts an early read on the zero-result
path; acceptance must reject that schedule for both helper instructions.

Step 3 still owns the remaining memory/speculation/deployment policies. Checked
recovery permissions and [concrete `validate_resume`](v1-runtime-resume.md) are
implemented with immutable whole-deployment captures. Engines do not yet enforce
these interfaces. Full executable approval remains unavailable.
Modeling a fault or a repair is never permission to execute a repaired context.
The existing scalar engines, compiler defaults and RTL retain their prior scope.
