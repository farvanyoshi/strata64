# Memory and deployment proof contract

Area A and C completion requires checked permissions, not merely state fields.
The verifier continues to reject unsupported arithmetic or protocol shapes.
Ordinary address, alignment and external-error faults remain architectural
outcomes; mandatory ownership and lease proofs cannot be deferred to an engine.

## Generation-bound handoff

The builtin protocol binds a complete declared object to a captured linear DMA
allocation and its standalone consuming wait. Its minimum actual extent must
cover the object. A completion receipt does not grant receiver permission.
The producer releases at a standalone unguarded mailbox send, naming the
receiver and the object's canonical remote-local pointer. The accepted send
captures the allocation identity, independently of the numeric payload. Only
publication of that same message by the receiver acquires ownership. Enqueue
acknowledgement, a fence, an old identical payload and a failed send cannot do so.

The pointer is region 2, physical core in bits 59..48, receiver thread in 47..46,
zero reserved bits 45..32, and object byte offset in 31..0. This is a supported
proof protocol, not a new hardware message format. Ownership may be logical on
a different core from the object's RAM. Subsequent accesses require both the
encoded owner and checked current holder. Remote footprints retain leases in
the physical receiver's local space. Unsynchronized races promise no values.

Handoff identities survive waits, faults, drains and message latching. They
participate in independent inclusion, nominal renaming, complete contracts and
concrete resume capture. A later transfer cannot retire provenance still used
by a send or queued message. The supported proposals are bounded one-shot
proof sites; unsupported recurrent protocols reject.

Acquiring ownership does not make an old software-cache copy fresh. Access
requires disabled cache, proved absence of an alias, or completed clean
invalidation. Dirty or pinned copies cannot be discarded to manufacture proof.

## Cache and DMA

Resource proofs cover every permitted hit, miss and victim, including dirty
eviction and partial failure. Guaranteed residency/absence and possible dirty,
pin and occupancy facts have distinct inclusion directions. External work,
inbound publication and actual requested size remain separate. Failure never
invents rollback, releases a live lease, or discards irreversible progress.
Unknown list contents require a static region/lease proof; saying an engine
will check them cannot establish resource safety.

## Instruction staging

Staging requires an independently validated inactive instruction-store range,
disjoint from all installed executable bytes and live control provenance.
It reserves the DMA tag and destination range. Successful wait only establishes
staged unverified bytes. It never adds control targets or executable permission.
Installation, combined multi-image approval and atomic executable-epoch changes
remain subsequent work.

## Gate

Both areas remain open until production-driver positive and adversarial cases,
independent reduced oracles, the complete regression suite, lint and generated
checks pass. Full image approval, broader speculation/assertion proofs and engine
implementation remain separate gates. Every supported restriction must produce
an actionable conservative rejection rather than unchecked success.
