# Architecture 1.0 implementation errata

These corrections resolve contradictions discovered while implementing the shared
V1 foundation. They do not reinterpret legacy experimental binaries. The catalog
binds the updated normative document bytes, so V1 identities change explicitly.

## E-001 — four wait budgets

There are four configurable wait budgets: async, DMA, mailbox and fence. Trap
service has no hidden fixed-duration budget. Handler instructions and suspended
wait retry overhead consume explicit modeled cycles. The former reference to a
fifth trap-service-return budget had no register, deployment field or behavior
and is removed.

## E-002 — cycle boundary and external eligibility

At boundary c, in this order:

1. Publish fixed-latency effects due at c from previously accepted bundles.
2. Service external events eligible at c, ordered by core/context/request sequence.
3. Latch wait success/error/deadline outcomes, including interrupted waits.
4. Recognize eligible interrupts (commit may defer recognition).
5. Publish successful wait completions that were not suspended/interrupted.
6. Select contexts and snapshot/validate/issue each core's bundle.

Newly issued external requests become eligible no earlier than boundary c+1.
An external delay of zero therefore still cannot linearize before issue has
completed. A response eligible exactly at a deadline wins over deadline failure.
A simultaneous interrupt suspends consumption/publication of that successful
wait; the latched success is retained for retry, rather than losing its deadline.
Different cores snapshot their issue inputs before any new issue effects publish.
Instruction issue/fault tie breaking within a bundle remains M/I/F/X/B order.

## E-003 — handler resume contracts

A resume contract is the deterministic canonical serialization of the verifier's
abstract entry facts at a bundle start, including register/mapping constraints,
resource/tag/lease state and control provenance. Its digest is derived by the
verifier; persisted input cannot introduce facts. On precise fault drain, pending
readiness constraints may be strengthened to ready, but their bound physical
results must have completed. A repair/resume must satisfy all remaining entry
facts at EPC, including checked value ranges and suspended resource identities.
Resume validation rejects incompatible repairs rather than bypassing verification.
Handler entries use their own clean register bank; suspended user resources do
not become handler resources. Retry and explicitly authorized quiet alternate
EPCs are separate cases. These contracts do not establish source-language memory
safety or exact call nesting.
