# Recovery evidence increment

This adds retained error evidence to the checked analysis, not permission to
resume a context. This historical increment was followed by checked canonical
contracts and [concrete recovery validation](v1-runtime-resume.md).
Error CSRs are refined only for a currently reported external fault with retained
evidence. Otherwise their contents remain unknown, including after return or
during an interrupt. The verifier does not invent a zero that could erase a
scheduled branch on retained fault information.

A wait that latches an external error retains the exact nominal request identity.
A fence with several possible failing requests produces a successor for every
permitted candidate, refining the selected request to error. It cannot silently
choose a convenient tag or forget which generation failed. Interrupting the wait
retains that choice with its original deadline and pending publication state.

Trap entry snapshots the selected request's tag bank/index, allocation identity,
decoded issue site/opcode, maximum extent, progress units/range and possible
irreversible effects. This historical snapshot survives tag discard and a
modeled alternate-path transition. It is separate from live requests: it
cannot complete, hold a lease or be resolved by a reused hardware tag number.

The checker validates origins and identity relationships and independently checks
snapshot inclusion. Joins retain possible progress/effects. Read-only entry
views expose tag/progress evidence without treating nominal analysis labels as
hardware generations. `ERROR_TAG` generation bits are conservatively unknown;
the analysis must never encode a nominal label as a hardware generation.

This changes internal state semantics, so the model/environment and checker
revisions advance to 4/3. It does not change instruction encoding, machine-profile
latencies, compiler defaults or either execution engine. This increment preceded
the [final static verifier gate](v1-final-acceptance.md).

The new fence cases exposed a missing lifecycle successor: a merged earlier
request could be both pending and completed, but only the pending case had been
explored. The relation now refines terminal prefixes before allowing each later
completion. An independent 49-mask-pair oracle checks coverage and prohibits
skipping an earlier request known to be pending. An all-success fence regression
also rejects halting before consuming its retained tags.

Fault views distinguish a terminal DoubleFault from the original suspended
cause. Each successful handler discard also appends a bounded history record:
tag bank/index, allocation and discard sites, opcode, maximum bytes/progress,
possible terminal success/error states and possible irreversible effects. The
record remains after releasing the tag/leases. At most 24 records can exist in
one suspension because handlers cannot allocate replacement work.

History records cover completed requests other than the selected reported
failure, including an earlier unreported error of a fenced sequence. Completion
of a later ordered request refines its earlier prefix to terminal alternatives.
Masking a congruence's known low bits can select ERROR_TAG's index without
assuming its unknown generation. Independent concrete mask tests challenge that
arithmetic refinement.

The checker validates every history record's decoded allocation/cancellation
sites, terminal status, progress and identity relationships. A saved wait may
reference a freed tag only through its actual retained history, never merely
because a policy string claims discard occurred. A pending suspended wait whose
allocation was discarded cannot gain vacuous fence success or a new error/deadline
outcome; its original timing remains retained and retry at that wait rejects.
Only separately authorized alternate recovery can abandon it.

Error evidence and discard history do not promise rollback or authorize repairs.
Checked recovery policy, canonical contracts and concrete resume matching are
now implemented; see [the interface](v1-runtime-resume.md). The evidence itself
is not execution permission. Engine adapters, installation transitions and full
image approval remain subsequent work.
