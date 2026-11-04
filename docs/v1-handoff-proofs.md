# Ownership handoff proof boundary

An external control proposal is a proof input, not an ownership permission.
Producer-side evidence is derived from the sealed checked joint graph and final
decoded bytes. The first supported producer form begins at an unguarded,
standalone consuming `dma.wait` for a live linear `dma.get` or `dma.put`.

Require the current producer to own the complete declared transferable object.
The captured command must protect that object with its correctly oriented local
lease. Its minimum actual extent must cover the object; a maximum reservation
envelope cannot establish that a short or zero transfer published all bytes.
Decode and validate the allocation and wait sites independently. A fence,
different tag, unproved command capture or unreachable proof site cannot supply
this evidence.

This evidence establishes only the producer half of a handoff. The consuming
wait's successful completion is separately represented by the checked receipt.
Consumer permission still requires a generation-bound release message, matching
mailbox acquire and cache invalidation or proven absence of stale copies.
Remote receiver leases and instruction-staging permissions remain separate.

Until those relations are implemented and independently checked, proposals stay
unresolved in production analysis. Neither producer evidence nor a mailbox
payload can turn a proposed transfer into executable ownership approval.

The evidence concerns captured command parameters at the declared pre-wait
control states. It does not assert the wait has issued or completed, advance a
fixed-interleave opportunity, or age a request. Positive programs overwrite live
count registers after command issue to ensure the proof uses captured operands.
Receiver publication remains dependent on separately checked completion receipts
and a future generation-bound mailbox relation.
