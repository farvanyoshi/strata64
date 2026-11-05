# Checked ownership handoffs

A control proposal is a proof input, never an ownership permission. The builtin
protocol is checked against final decoded bytes and the independently checked
joint graph. `checker/handoff.rs` separately validates every permission increase.
Neither these proofs nor `ProducerEvidence` constructs an approved image.

## Producer, release and acquire

A begin site is a standalone, unguarded consuming `dma.wait` for a captured
linear `dma.get` or `dma.put`. The producer must currently own the complete
transferable object. The correctly oriented local lease and **minimum actual
extent** must cover it. Maximum reservation size, a fence, a different generation,
poisoned parameters, an unreachable site and a partial/zero transfer cannot
establish publication. Captured parameters survive later register rewrites.
Possible dirty cached aliases must be flushed before transfer.

The successful consuming wait creates a receipt for that allocation. A publish
site must be a standalone, unguarded `mbox.send` with a proved route and the
object's canonical remote-local pointer. It changes the object from transferring
to released, without granting receiver access. The accepted send captures a
linear delivery token tied to the object, producer, receiver and DMA identity.
An unrelated or older equal numeric payload has no such token.

Only consuming publication of that exact delivered message acquires the object.
Its latched identity, sender, payload, FIFO position and receipt must match.
Acknowledgement means enqueue, not consumption. A suspended receive keeps the
same message and original wait; a return cannot pop twice or renew its budget.
At acquire, the token on any remaining **terminal** sender tag is retired. Its
allocation, captured operands, status and irreversible progress remain intact.
This permits subsequent checked transfers even if an acknowledged or errored
sender tag still awaits consumption. A pending sender cannot lose its token.

Mailbox error progress is atomic: zero means no enqueue, eight means an enqueue
survived the error. The receiver may acquire an eight-byte delivery even when the
sender subsequently faults. Error handling never retracts messages or invents
rollback. Recovery/discard authorization remains governed by Area D.

## Addresses, leases and freshness

The pointer is region 2, physical object core in bits 59..48, receiving owner
thread in 47..46, reserved bits 45..32 zero and byte offset in 31..0. Logical
ownership can belong to a context on another core; the checked holder and the
pointer's owner selector must both match. This is a supported proof protocol,
not an extra hardware message format. Unsynchronized races promise no values.

Remote reads and writes reserve footprints in the physical receiver's local
space. Linear, snapshot/memmove copy, negative-stride 2D and known-list DMA retain
those leases through consuming wait/discard. Ordinary accesses, commit ranges
and every other active or suspended context are checked against them. Source
stability and destination publication cannot be replaced by a send acknowledgement.

Acquisition invalidates freshness guarantees, not physical cache contents.
Access requires a disabled cache, independently proved absence of stale aliases,
or completed clean invalidation. A subsequent successful fill establishes a new
fresh copy. Dirty/pinned copies cannot be silently discarded. Remote cached
backing lines retain permission/lease obligations during fill, dirty eviction
and flush. The return-to-owner fixture exercises invalidate, refill, dirty store
and flush after two transfers.

## Bounds and evidence

Proposals are bounded one-shot proof sites. A new transfer requires a new checked
producer allocation; an old numeric payload cannot authorize a new generation.
The builtin currently begins transfers on objects physically local to that
producer. A remote holder can stage into its own owned object or use a supported
local relay. Unknown routing, list data, alias relationships and unsupported
recurrent protocols reject explicitly. These are proof limits, not extra ISA
faults or permission supplied by annotations.

Nominal references participate in typed partition keys, consistent renaming,
joins, independent inclusion, canonical contracts and concrete resume mappings.
The reduced acquire oracle constructs 128 combinations without verifier transfer
functions; only the complete protocol authorizes acquisition. Positive tests
cover both threading modes, both cores, stale equal payloads, terminal send
errors, remote DMA families and interruption of a latched release. Persisted
handler digests are regenerated and checked in the interrupt fixture.
