# Recovery evidence increment

This adds retained error evidence to the checked analysis, not permission to
resume a context. Handler authorization, canonical resume-contract digests and
runtime `validate_resume` remain open Step 3D obligations.

A wait that latches an external error retains the exact nominal request identity.
A fence with several possible failing requests produces a successor for every
permitted candidate, refining the selected request to error. It cannot silently
choose a convenient tag or forget which generation failed. Interrupting the wait
retains that choice with its original deadline and pending publication state.

Trap entry snapshots the selected request's tag bank/index, allocation identity,
decoded issue site/opcode, maximum extent, progress units/range and possible
irreversible effects. This historical snapshot survives tag discard and an
authorized alternate-path transition. It is separate from live requests: it
cannot complete, hold a lease or be resolved by a reused hardware tag number.

The checker validates origins and identity relationships and independently checks
snapshot inclusion. Joins retain possible progress/effects. Read-only entry
views expose tag/progress evidence without treating nominal analysis labels as
hardware generations. `ERROR_TAG` generation bits are conservatively unknown;
the analysis must never encode a nominal label as a hardware generation.

This changes internal state semantics, so the model/environment and checker
revisions advance. It does not change instruction encoding, machine-profile
latencies, compiler defaults or either execution engine. The full-verifier
approval gate remains closed.
