# Step 2 common foundation — entry/state increment

Step 2 is **not complete**. This increment extends the common foundation;
it does not finish any Step 3 verification area or open execution approval.

## Implemented in this increment

- Explicit bootstrap, ordinary control-flow, drained-handler, retry and alternate
  quiet entry kinds. Entry facts are opaque analysis proposals, not certificates.
- Production inference and independent root checking derive their bootstrap bank
  through the common entry machinery rather than separate reset assumptions.
- Ordinary successors can be derived through the instruction transfer relation.
- Fault entry starts from the pre-issue bank, preserving whole-bundle cancellation.
  Earlier pending fixed effects drain for their actual maximum remaining latency;
  pending commit publication finishes. Draining does not consume tags or epochs.
- Separate fresh supervisor handler registers with the context's declared trap
  floor/top. Suspended user registers, resources and wait state remain separate.
- Unchanged retry and quiet-alternate proposal checks, including quietness,
  context/profile/deployment matching, target fact inclusion, double-fault rejection
  and rejection of automatic retry after deadline/external errors.
- Explicit original wait start/deadline and completion latch. T responses remain
  hidden until the original deadline; exactly-on-deadline success wins. Late or
  duplicate/backdated events cannot overwrite a sampled result. F completion and
  external-error facts are separate. Retry does not allocate a fresh duration.
- Wait entry retains its request; observing completion neither reissues the command
  nor consumes its tag. Handler suspension/retry preserves that original wait.

These transitions have focused positive/negative unit tests, including a wait
reached through actual decoded request issue. A handler-PC proposal is not proof
that code there is an authorized handler; Step 3 must check code permissions,
entry metadata, handler transfers and every return contract. No runtime repair
or `eret` permission is produced here.

## Still needed to close Step 2

- Carry the new entry/suspension/wait facts through the main invariant map and
  independently check all entry kinds. The production deployment analysis still
  rejects handlers/interrupts rather than initializing them as reset roots.
- Represent interrupted nop/branch delays and advance suspended state with all
  permitted external-event outcomes through drain, handler and retry.
- Complete symbolic request-generation/status/progress state, cancellation and
  irreversible-error facts rather than relying on occupancy/completion summaries.
- Integrate scheduling ownership, blocked/ready contexts and deployment ownership
  transitions into the common state/join/subset relations.
- Check the richer state under inference/checker budgets and adversarial joins,
  including forged entry assumptions and incompatible suspensions.

Canonical resume-contract emission and runtime `validate_resume` belong to Step 3D;
this increment provides only some of their common-state prerequisites. The current
entry proposals cannot be converted into `VerifiedImage` or execution permission.

Validation: 164 Rust tests, all 33 regression stages, strict Clippy,
specification/generated checks and both RTL lints pass. The six new focused
tests exercise the entry/wait derivations; this does not close Step 2.
