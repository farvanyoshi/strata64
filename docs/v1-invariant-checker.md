# Independent validation of inferred facts — checker revision 13

This closes the independent-inference-checking subsection of Step 2 when the
acceptance report records its gate as passed. The historical Step 2 gate uses
state-model revision 2/checker revision 1. Revision 2 of the checker validates the
revision 3 state's captured parameters and possible extents independently.
It also checks shared writeback calendars and simultaneous leases/accesses in
the complete reachable deployment state before publishing resource evidence.
Revision 3 independently checks revision 4's latched error references and retained
failure snapshots and bounded discard histories, including identity aliases,
decoded allocation/discard sites, terminal status, progress and irreversible
effects after tag discard. A policy string cannot justify a dangling wait:
the retired allocation must have actual checked history.
Revision 4 preserves immutable original fault/handler origins, retains the complete
checked joint graph and checks typed return provenance against decoded predecessor
and fetch facts. Canonical contract production requires that sealed evidence.
Revision 5 explicitly audits handler admission before every issue dispatcher,
including known cancellation and special-control paths. Static policy evidence
requires the sealed graph and exact input binding.
Revision 6 exposes checker-owned inclusion to the concrete resume matcher.
Revision 7 independently checks every host retry edge: one original drained
retryable suspension, unchanged joint state/phase/resources, and one fetch cycle.
Typed records retain both handler and host returns under the common budgets.
Revision 8 checks occupied-way bounds, guaranteed-residency capacity, inclusion
direction and concrete cache counts. Canonical contracts include the new field.
Revision 9 independently validates producer-side ownership proposals against
checked allocation/wait bytes, current ownership and minimum actual extents.
Producer evidence does not authorize a receiver or discharge the handoff gate.
These revisions do not confer executable image approval.

## Trust boundary

Inference proposes an internal, in-memory certificate. Only the checker can
construct `CheckedInvariants`, and production annotation validation requires that
token. Entry views, resource evidence and reports are published after the whole
certificate succeeds. There is no persisted-certificate input or public unchecked
conversion. Exact inspected image/catalog/profile/ABI/deployment/proof/control
identities remain bound to the facts.

The trusted semantic base consists of the closed decoder/effects definitions,
validated profile/deployment, checked instruction/boundary transition relation,
and checker code. The checker does not call inference joins, widening,
normalization or convergence logic. Shared instruction semantics are intentional;
independently implemented reduced concrete oracles challenge that shared base.
This is inductive certificate checking, not a second ISA simulator or a formal
proof that the trusted semantic code has no bugs.

## Structure, indexing and inclusion

Every proposed state passes structural validation before key interpretation,
indexing through its references or execution of a transition. Checks cover
context/core/mailbox membership, constant registers, physical mappings and pending
destinations, predicate/status domains, numeric/timing representations,
request definitions/order/captures, wait relationships, separate suspended banks,
cache geometry, epochs, ACT, scheduler state and ownership references. Malformed
facts reject with diagnostics; normalization cannot silently fix them.
The whole payload is validated before any proposed key is inspected. Raw memory
accounting uses component sizes and allowances, without constructing keys or
normalizing nominal identities. A malformed later state cannot be hidden behind
an earlier key mismatch.

Worklist keys are typed structures rather than formatted debug strings. They
partition execution/resource shapes and index the candidate graph. Key equality
alone cannot establish inclusion. The checker explicitly compares each component.
Possible poison, errors, progress, leases and pending effects cannot disappear;
claims about ranges, exclusions, checks or preparation readiness cannot become
stronger without an independently checked predecessor.

Request identities are compared with a bijective correspondence, consistently
across allocations, waits, fence references, mailbox messages, transfers and
receipts. They are nominal proof labels, never concrete hardware generations.
Affine symbols use checker-owned correspondence with consistent relative offsets
within each register/resource bank. Consistent renaming and valid abstraction
are accepted without invoking inference canonicalization. ACT comparison preserves
replacement order when validation identities are retained; forgetting all known
validation does not invent newly available physical ACT capacity.

## Initialization and graph checking

Architectural bootstrap is expressed directly from inspected inputs, independently
of inference's reset constructor. It must be included in the proposed root.
Starting there, the checker regenerates all possible instruction/boundary edges,
checks target coverage and component inclusion, and follows only these checked
edges. Every candidate partition needs a bootstrap predecessor path. A handler,
retry root or loop invariant cannot initialize itself.

Loop initialization and back-edge preservation are separate obligations. Proof
annotations are validated only after invariants have passed; an assertion cannot
supply the assumption used to validate itself. Unresolved handler, repair and
ownership policies survive checking and cannot become execution permissions.
Diagnostic predecessor paths are reconstructed from checked edges, with the
nearest eight edges retained for bounded diagnostics. Inference's diagnostic
predecessor map is not part of the certificate.

Validation, traversal and inclusion consume the shared one-million-expansion
budget. Retained-state accounting remains capped at 512 MiB by default and
transition/checker scratch at 32 MiB. Explicitly smaller budgets are supported;
exhaustion returns no checked token. These are conservative accounting limits,
not measured process RSS bounds.

## Evidence and reproduction

Tests check a hand-constructed startup/halt certificate without running the
worklist, valid conservative invariants, consistent identity/affine renaming,
loops and widening, plus mutations of registers, poison/dependencies, readiness,
calendars, preparations, requests/leases/progress, waits, suspensions, cache/ACT,
epochs and ownership. Malformed shapes, duplicate/dangling identities, disconnected
entry islands, binding changes and resource-limit exhaustion must reject without
panics. The independent small-domain oracle checks 295,936 inclusion pairs and
wrapping arithmetic against concrete values.

```sh
cargo test --offline --lib v1::verify::checker -- --nocapture
cargo clippy --offline --all-targets -- -D warnings
python3 scripts/check.py
python3 scripts/report_v1_foundation.py
python3 scripts/report_v1_verifier.py --from-acceptance-log
python3 scripts/package.py
```

Evidence is published in `reports/v1-invariant-checker-tests.log` and
`reports/v1-verifier-progress.json`. Full-verifier, Phase 1 and both V1 engine completion flags remain false. The
concrete matcher is a checked verification-layer interface, not an execution API.

Revision 10 includes checker-owned comparisons for payload/external-work ranges,
linear delivery tokens, local/pending word guarantees, cache absence/freshness
and possible remote backing. A separate handoff policy checks producer bounds,
release, consuming acquire and terminal-token retirement. It does not call
inference's ownership helper to authorize a permission increase. The 128-case
reduced acquire oracle and forged message/receipt certificates challenge it.

Revision 11 adds checker-owned correspondences for nominal speculative generations,
scaled affine aliases and predicate outcome guarantees. Store data, possible ACT
validity and counter-spill partitions have explicit inclusion directions. Loop
proofs consume edges recomputed and checked by this module, including pre-widening
initialization facts; worklist predecessor annotations never establish a bound.
The B/E checkpoint adds literal assertion certificates, 324,000 comparison pairs,
37,440 byte-forwarding cases and independent ACT histories.

## Core/image deployment extension

Step 4 uses model 10, checker 12, execution-content format 2 and contract format 6.
Program, annotations, physical-origin instruction references and handlers select
the assigned core image. State identity, resources and contract alternatives bind
the whole deployment. Joint handler records carry a core key; legacy shared-image
records carry null. Old persisted contracts must be regenerated and all members
rechecked. See [the Step 4 contract and evidence matrix](v1-approval-design.md).

Checker 13 additionally derives DoubleFaultStop requirements from sealed terminal
states. See [the final audit](v1-final-acceptance.md); regenerate persisted claims.
