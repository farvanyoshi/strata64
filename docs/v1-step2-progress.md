# Step 2 common foundation

**All three Step 2 subsections are complete.** The source-bound checkpoint uses
state-model revision 2/checker revision 1, with 203 Rust tests and all 33
regression stages passing. Subsequent Step 3 extensions use state-model revision
5/checker revision 4. Current acceptance and verifier reports record that later
evidence; the full-verifier and execution-approval gates remain closed.

## Replacement scope

Inference, instruction/boundary transitions, entry derivation, partitions, joins,
widening, nominal canonicalization and independent subset checking now use one
unified deployment state. Separate register/resource banks are components of that
state, not independently approved per-thread analyses. Mutable entry and wait
proposal APIs have been removed. `EntryFacts` is a read-only projection.

The driver reaches bootstrap, ordinary entry, drained handler entry, retry and
quiet alternate entry through checked predecessor transitions. It models separate
banks, cancellation, fixed-effect/commit drain, DoubleFault, request lifecycle
and irreversible progress, original F/T waits, saved delays, scheduler ownership,
mailboxes and explicit object-transfer intentions. Modeling a handler, repair or
handoff never establishes its authorization.

The [state-model contract](v1-state-model.md) documents the inputs, finite domains,
cycle boundary order, lifecycle, limits and APIs. Production-driver tests and the
independent reduced boundary oracle cover the replacement; final regression
results belong in [verifier evidence](../reports/v1-verifier-progress.json).

## Independent checking and fault behavior

- **Independent inference checking:** the state-level checker independently
  derives bootstrap and checks every reachable predecessor, successor and subset
  obligation. Checker revision 1 established structural validation, typed partition keys,
  checker-owned component inclusion and explicit identity correspondences. It
  never invokes inference's joins, widening or normalization. See the
  [checker contract](v1-invariant-checker.md) and current acceptance gate. This does not complete
  the five Step 3 proof areas or all possible annotation proof techniques.
- **Architectural fault behavior:** the exhaustive opcode policy and static audit
  separate mandatory proofs from permitted dynamic faults, including known-fault
  bundles, inactive guards, parsing/privilege failures and cancelled waits. See
  [the fault-analysis contract](v1-fault-analysis.md) and its acceptance gate.
  Faults cancel the current bundle while preserving earlier effects/resources.
  Required dynamic checks remain reported.
  Handler authorization and repaired-state execution are still Step 3D work.

The completed Step 2 checkpoint is pinned to its tested source commit in
[v1-step2-gate.json](../reports/v1-step2-gate.json). Its independent-checker
predecessor is recorded separately in
[v1-invariant-checker-gate.json](../reports/v1-invariant-checker-gate.json).
Subsequent Step 3 extensions do not rewrite those historical source identities.

Step 2 is not being used as a synonym for the full verifier. Remaining Step 3 work
includes complete memory/cache/DMA proofs, speculation and bounds policies,
whole-deployment handoff/interrupt policies, canonical resume contracts and runtime
`validate_resume`, independently validated broader proof facts and immutable
execution approval. Shared installation/replay interfaces and both V1 engines
remain subsequent work.

Current work in the [five verification areas](v1-verification-areas.md) is
reported separately. The external-solver roadmap is present and linked from
the README; builtin remains the only available backend.
