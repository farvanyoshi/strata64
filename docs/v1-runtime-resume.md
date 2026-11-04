# Concrete resume validation

This implements the verification-layer resume interface before either V1 engine.
It does not execute a return, install code or construct `VerifiedImage` approval.
Area D also derives recovery/interrupt and terminal-discard permissions from
the sealed checked graph. Its completion gate is recorded by acceptance; engine
adapters and enforcement remain later work.

## Capture and trust boundary

`ResumeStateView` is a read-only view of one immutable, whole-deployment runtime
capture. Concrete register banks contain scalar bits, complete 256-bit vectors,
predicate bits, branch values, counters, mapping and poison. Resource/control
metadata comes from an opaque, private-constructor `ResumeCapture`, not caller
assertions, parsed certificates or public `EntryFacts`.

A trusted backend adapter must capture physical banks and bound pending-result
payloads, exact relative timers, actual request status/progress/operands, leases,
ACT/cache/epochs, suspended state, scheduler/calendars, ownership and retained
execution provenance atomically. It must retain wire allocation identities and
the original suspension anchor. No model inference or host elapsed time supplies
runtime facts. Backend capture adapters belong to the later engine/installer
work; the implemented matcher is tested with internal concrete captures.

Capture rejects abstract status unions, nonsingleton numeric/timing fields,
missing banks, inconsistent physical constants, identity aliases or impossible
resource states. Numerically unknown vector facts require all four concrete
words; unknown vector arithmetic is not implemented by this verifier. Any
unrepresentable concrete-to-contract mapping rejects explicitly.

Trusted provenance remains opaque. The host can propose replacement concrete
values only for the suspended bank being resumed. Repairs invalidate dependent
ACT identities, predicate facts and branch preparation tokens and cannot change
pending payloads or another context. A captured preparation may age in modeled
cycles; a repair cannot manufacture preparation readiness.

## Matching and recovery

`validate_resume` requires the exact inspected inputs, matching persisted handler
metadata and capture binding. It matches one complete checked pre-`eret` joint
alternative, including the handler bank, saved user bank, other contexts and
shared services. It never builds a valid deployment by independently selecting
one alternative per context. The matcher uses checked typed facts retained with
the canonical contract; it accepts no serialized fact imports.

Wire owner/tag/generation identities correspond consistently to nominal proof
identities. The original wait identity/budget, immutable fault/handler origins,
saved explicit delay and retired external-effect history survive repairs.
Elapsed modeled cycles reduce deadlines; they never renew them. External effects
and discarded allocations cannot be resurrected or silently replayed.

Successful validation returns immutable match information tied to the capture,
image epoch, handler contract, context and restart PC. It is not image approval
or a transferable permission to resume a different later snapshot. A future
engine must validate and consume the same atomic capture at its return boundary.
Host-stopped retry uses a dedicated checked return transition, not an ordinary
entry or fabricated handler. The production relation explores a zero-time host
return followed by the existing one-cycle resume fetch, alongside the stopped
outcome and other contexts' execution. Earlier fixed effects must have drained.
Only the original retryable PC/wait/delay is eligible; arbitrary host alternate
PCs remain unsupported. A return retains the original resources, wait budget and
all trap control state. Derived host contracts are bound to exact inspected inputs
and canonical fact hashes; no persisted input can add a host entry.

## Required evidence

Require valid conservative matches and rejection of forged bits, poison,
mapping, preparation, tag generation/status, leases, errors, deadlines/delays,
ownership, scheduler phase, stale binding/epoch and partial external history.
Charge capture validation, matching, retained typed facts and identity mapping
to the shared expansion and memory limits. No exhausted operation returns a
partial validation result. Complete Step 3 and image-approval gates stay closed
until their separately recorded acceptance obligations pass.

## Static recovery policy

Derive return permissions and terminal-discard evidence from sealed checked
predecessors. A persisted digest or TSTATUS value alone is not authorization.
Require the original declared supervisor handler, completed fixed drain, a quiet
trap bank and a final decoded `eret`. Original retry requires the architectural
retryable cause and every original wait allocation to remain present. Saved
explicit delays and original waits are distinct return kinds. A quiet alternate
requires an explicit checked EPC/skip update and a resource-quiet saved bank.
The selected external failure must retain matching terminal discard history.

Discards require the decoded handler-only operation and a proven terminal
allocation. Preserve possible errors, partial effects and the original request
identity; no effect is rolled back. A later explicit user command creates a new
allocation under ordinary tag proofs; it does not replay the retired generation.
Missing interrupt/host-restart authorization remains an unresolved gate.

The concrete capture boundary is the core issue substep before scheduler
selection and instruction issue. Return matching proves that the selected return
context is the one covered by a checked alternative at that same joint boundary.
Both the original capture digest and the complete proposed-state digest are
returned, so a successful match cannot be substituted for different repair bits.

## Calling the verification-layer interface

A later trusted backend supplies `ResumeCapture`; the public API deliberately
cannot construct one from parsed facts or asserted metadata. Given that capture:

```rust,ignore
let view = ResumeStateView::new(&capture, context, Some(&repaired_registers))?;
let matched = validate_resume(&inputs, &report.resume_contracts, &view, &options)?;
```

`matched` binds the original capture and complete proposed-state digest. A future
engine must enforce that same atomic state and epoch when consuming the match.
No API here installs an image, advances execution or grants arbitrary host PCs.
`resume-contracts-v1` reports handler digests and derived host-retry digests without
accepting persisted host targets. Format 3 invalidates earlier scheduled evidence.
