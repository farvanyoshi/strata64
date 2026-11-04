# Resume-contract design and implementation

This records the Step 3D verification-layer implementation boundary. The versioned
[execution-content identity](v1-execution-binding.md), [checked canonical
contracts](v1-resume-contracts.md) and persisted digest validation are implemented.
The [static handler admission policy](v1-handler-policy.md) is implemented.
Concrete runtime matching and recovery/interrupt authorization are now
implemented in [the verification-layer interface](v1-runtime-resume.md).
Current contracts and recovery views do not authorize execution.

## Noncircular identity binding

The complete ELF identity includes the claimed handler resume digests. A derived
contract cannot hash that complete identity into its own payload: doing so would
require a cryptographic fixed point.

Use two distinct bindings:

1. A deterministic execution-content binding covering final code/data/BSS region
   addresses, flags and bytes, catalog/profile/ABI identities, deployment/proof
   identities and independently derived control metadata. It excludes the
   claimed resume digests themselves. Handler PCs and context association remain
   covered; digest claims confer no authority.
2. Full immutable image approval binds the exact ELF/manifest bytes, including
   the now-validated contract claims. It remains unavailable until every required
   verification area passes.

The implemented projection is explicitly named/versioned and recomputed from
inspected inputs. Future contract parsing must reject unknown or stale versions.
This is a verifier-format decision, not an instruction-encoding change.

## Derivation and canonicalization

Only independently checked joint states may supply contracts. The existing
public entry views omit register/resource constraints and cannot substitute for
that derivation. The checker now retains an immutable complete graph and checked
return edges;
the producer serializes their complete joint obligations into a content catalog.

Include physical register/mapping facts, poison/dependencies, visibility,
preparation provenance, counters, tag allocations/captured operands, leases,
cache/ACT/store epochs, original waits and explicit delays, privilege/entry kind,
failure/discard evidence, shared calendars, scheduler and ownership constraints.
Treat alternative joint states as a disjunction; independently joining unrelated
contexts must not invent a valid deployment.

Canonical nominal labels express alias relationships, not hardware generations.
Assign them through a deterministic checker-owned traversal and preserve every
reference, including latched failures and retired evidence. Do not reuse
inference normalization as a proof of consistency. The existing canonical JSON
rules still apply; any signed affine offsets need an explicitly specified string
representation because metadata numbers are unsigned.

A handler digest must cover its checked context/entry alternatives and every
permitted retry or quiet alternate. Persisted annotations may not add entries or
strengthen facts. Validate unnecessary supplied claims too.

## Runtime matching and authorization

Provide the planned read-only `ResumeStateView` over concrete engine/installer
state and verification-layer `validate_resume`. It must check one complete
derived alternative, including the current deployment phase and shared resources.
An implementation cannot approve a context independently when another context's
pending writes or leases can conflict.

Match concrete request owner/tag/generation/captured-command identities through
an explicit consistent correspondence. Never compare a hardware generation with
a nominal analysis label. Account for events that occurred during modeled
handler cycles, retained original deadlines, latched outcomes and saved delays.
No repair grants fresh time or replays a command whose external effects may
already have occurred.

Handler code now passes the static subset/privilege/stack checks; complete
repair and recovery authorization remains required. Retrying the original wait and abandoning it for a quiet alternate remain
different cases. Cancellation before an error is latched, deadline recovery,
partial irreversible effects and terminal DoubleFault require complete policy.
Retained discard history now records unreported terminal errors too; it does not
authorize resuming after them or finish those policy obligations.

Tests must cover matching conservative facts as well as tampered identities,
wrong mappings, stale digests, lost deadlines/delays, unauthorized ownership,
discard/reuse, pending preparations, partial effects and cross-context conflicts.
Neither inspection, unchecked certificates nor public report/view objects may
convert into resume or image approval.

## Implementation order and remaining gates

1. **Complete:** retain checker-private complete joint facts and checked predecessor edges for
   handler entry and every `eret` destination. Entry views remain projections;
   no public caller can substitute a bank or supply its own invariant.
2. **Complete:** define a complete versioned canonical state encoding with explicit nominal
   alias correspondence, byte/vector representation and signed affine offsets.
   Challenge it with consistent renaming, reordered maps and one-field mutations.
   Bind its header to the implemented execution-content format, checker/model
   revisions and solver/tool identity. Validate every persisted handler claim,
   including unused claims.
3. **Implemented:** static handler subset/privilege/mapping admission
   and trap-stack ownership checks now operate against the checked graph. Checked
   repair/recovery and interrupt permissions are derived against entry alternatives. Distinguish ordinary retry, saved-delay retry,
   original wait retry and quiet alternate; retained discard/error evidence must
   prohibit replay or invented rollback. A T deadline is never renewed.
4. **Implemented:** read-only concrete runtime view and matcher against one entire checked
   joint alternative. Test arbitrary repaired values, generations, leases,
   counters, scheduler phase and cross-context calendars. Return diagnostics for
   unsupported concrete mappings instead of defaulting to approval.

All four parts now pass the regression gate and recorded positive/adversarial
evidence; see [the D checkpoint](../reports/v1-step3-d-gate.json). Engine adapters
and full image approval remain separate. Identity derivation alone never grants
permission to execute.

The [format reference](v1-resume-contract-format.md) describes verifier facts,
not concrete checkpoint bytes. The runtime interface must distinguish constraints
readable directly from architectural state from provenance requiring trusted
execution history. Caller-supplied dependency/range assertions cannot replace
that history. Unsupported mappings must reject. Hardware generations require
a consistent correspondence to nominal request labels. Host-stopped repair
also needs that concrete interface.
