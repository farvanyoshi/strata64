# Static handler admission policy

This Step 3D increment checks the instruction-level handler subset through the
production joint-state driver and again at the independently checked graph
boundary. It does not authorize concrete repairs or open execution approval.

## Admission before cancellation

Every potentially active handler operation must satisfy the subset before wait,
trap, special-register, return or definite-fault dispatch. A known dynamic fault
cannot waive a static restriction. A provably false guard contributes no operation;
an unknown guard must be safe on its active alternative. Ordinary local address,
poison and parsing faults remain dynamic and can stop as DoubleFault. A forbidden
second `trap` is a static rejection, rather than an approved way to stop a handler.

The allowed families are ordinary local scalar/vector memory, scalar/vector/FP/
crypto/parsing arithmetic, direct branches, unprepared native calls and returns,
explicit delays, halt, special-register access, saved-request discard and `eret`.
Existing timing, quiet-entry, stack/ownership, lease, repair-window, drain and
return-whitelist checks still apply. Faulting bundles cannot bypass these checks.
Handler native control cannot use the suspended user's preparation entries.

Async/global memory, DMA, mailbox, software-cache, speculation and loop commands
are forbidden. This includes `chk.s`/`chk.a` and prepared control. The builtin
subset also rejects trap-bank LC/EC/RRB special-register aliases, including reads,
to keep loop commands out of handlers. This is a documented conservative verifier
restriction, not a new general special-register encoding rule. Saved-user loop
state remains accessible through the validated physical CTX repair window.

An active trap bank must remain supervisor with RRB zero. A `PRIV` write that
could successfully drop to user is rejected; `eret` is the bank-restoring exit.
Invalid ordinary special-register operands still retain their architectural
fault behavior. Reads/writes of the saved physical bank cannot fabricate a
preparation token or pending-result readiness. Trap-stack accesses must remain
within the current context's declared trap range and respect suspended leases.

## Version and evidence

Policy revision 1 uses state-model revision 5 and checker revision 5. Existing
claimed resume digests must be regenerated and rechecked under these revisions.
No instruction encoding, machine profile or legacy execution engine changes.

## Parallel special-register reads

Every active `mov.sr` reads the common control snapshot from before the whole
bundle issues, including updated wait budgets, trap status and the saved repair
window. It may occupy either I slot and coexist with other compatible effects.
Guard decisions use the same pre-issue predicate snapshot as ordinary operations.
A false guard retains the destination; an uncertain guard retains both permitted
alternatives. A simultaneous predicate write cannot change that decision.
No post-issue overwrite of a destination may invent an active read, drop an
inactive path, or substitute reset configuration for the current control state.

## Evidence and remaining work

Read-only static policy evidence is derived only after the full invariant graph
has passed checking. It binds the exact analysis identity and records each
reachable original handler/context, actual issue sites, effect families and
checked return sites. It is not a permission to invoke an unused handler, import
facts or resume a repaired context. Unused declarations have empty evidence.

Canonical metadata validation remains separate. The remaining Area D obligations
include authorized discard/recovery and irreversible effects, complete interrupt
policy, concrete resume-state matching and a runtime `validate_resume` interface.
The full-verifier gate and all five Step 3 completion flags remain closed.

Acceptance includes 31 forbidden-dispatch fixtures, eight independent pre-issue
guard/slot decisions, updated control-budget and saved-window reads, unknown
guards, and a speculative-guard laundering regression. A false control read
cannot erase a reachable call quiet-point violation. Static evidence also tests
exact binding and common budget exhaustion.
