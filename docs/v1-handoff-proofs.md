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

Current control proposals are one-shot model events. Producer evidence covers
every checked source where that declared begin is still unapplied; a static
site record cannot be reused as permission for a later allocation or generation.

## Remaining receiver relation

The next implementation must retain the consumed producer allocation's nominal
identity through its release message and the receiver's consuming publication.
Bind the message to the object, sender, destination and allocation; an older
queued message with the same numeric payload cannot acquire a new generation.
A send acknowledgement proves enqueue, not consumption. An interrupted receive
must retain the same latched message and acquire only once on publication.

Ownership cannot become executable receiver permission merely because a
`PublishOwnership` proposal appears at a PC. The current model's proposed owner
change remains unresolved until the checked release/acquire relation replaces
that shortcut. Check consumer cache freshness at access, using explicit clean
invalidation or proved absence of stale copies. Dirty/pinned lines and partially
failed writeback cannot be silently discarded to establish freshness.

New release/acquire identities and receipts must participate in the unified
state's canonicalization, joins, independent inclusion, complete contract
encoding and concrete resume generation mappings. Bound their retained history
by live objects/protocol resources, not growing absolute cycles. Prove remote
address permissions and receiver leases against the resulting complete joint
state on both cores. Instruction staging needs its own inactive-region contract;
neither these messages nor DMA writes may grant executable permission.
