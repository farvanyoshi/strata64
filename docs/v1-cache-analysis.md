# Cache residency proof domain

The cache analysis distinguishes guaranteed resident line identities from an
upper bound on occupied ways in each set. An absent occupancy entry means zero.
This is verifier evidence, not a new hardware replacement policy. Concrete LRU
and round-robin ordering remain defined by the architecture.

A successful fill of a guaranteed resident line is a tagged no-op. Otherwise,
if the occupied-way upper bound is less than the set's way count, an invalid way
must exist: all guaranteed residents survive and the bound increases by one.
When the set may be full, retain pinned residents and forget other possible
victims rather than guessing replacement order. The new known line becomes
guaranteed resident. An unknown line conservatively affects every possible set.
Bounds saturate at the physical way count, so repeated fills have finite state.

A guaranteed resident tag proves a hit. An empty possible set, or a complete
known resident set that excludes the target, proves a miss. The miss preserves
the scalar value, poison, predicate relationships and ACT identity. A store miss
does not dirty a line. Unknown hit/miss results remain a conservative union;
predicate readiness and four-cycle reservations remain explicit.

Joins intersect guaranteed residency and take the maximum occupancy bound.
The independent checker compares occupancy bounds in the opposite direction
from guaranteed resident sets. It validates that guaranteed residents fit both
the bound and physical capacity. Known-present invalidation can reduce the
bound by one; invalidation of a possibly absent line cannot establish a decrease.

Pinning follows the normative limit of one pinned way per set, including a
multiway set. A fill may preserve that pinned line while using other ways.
No-op fills, pin/unpin, invalidation and flush retain their existing set/tag
reservations. Failed fill/flush discard retains conservative residency/dirty
facts and never installs partial inbound data or invents rollback.

Concrete resume captures enumerate actual residents and require their occupancy
counts to agree exactly. Canonical contracts retain the abstract upper bounds.
Independent concrete set traces and forged-bound certificates challenge the
analysis through the production driver.


## Completed memory/deployment policies

The [A/C checkpoint](../reports/v1-step3-ac-gate.json) records the final gate.
Guaranteed absent tags and fresh-under-current-ownership tags are separate from
possible residency, dirty sets and pins. Joins intersect those guarantees; the
independent checker cannot strengthen them. Geometry and line identities are
validated before division, indexing or normalization. Remote backing maps are
possible obligations and cannot be dropped by inclusion.

A fill captures all possible remote victim-write and incoming-read leases.
External work can include a dirty victim's writeback; inbound publication is a
separate extent. Resident fills and clean flushes require zero external work.
Unknown outcomes remain conservative, including the earliest possible completion.
A failed fill retains its old valid data/tag; dirty may conservatively remain
possible after confirmed writeback. Flush error retains possible dirty state and
irreversible progress. Only successful consuming publication establishes the new
line or complete cleanliness. One-way successful replacement proves its sole
victim clean; multiway summaries retain other possible dirty ways.

Twenty independently enumerated byte prefixes challenge dirty eviction in full
one- through four-way sets. Existing physical-way traces independently challenge
LRU/RR choices. A full 128 KiB, 512-set, four-way configuration, lookup, clean flush
and disable also pass. Its adjacent private data reservations form one exact
whole-cache lease; per-set busy reservations remain explicit.

The analysis overapproximates victim choices instead of implementing numerical
cache execution. It can reject a safe program when a possible old alias, dirty
set or unknown victim prevents a proof. Explicit flush/invalidate/disable and
bounded addresses provide supported alternatives. The two larger cache-reacquire
and interrupt fixtures use explicit four-million-expansion / 2 GiB retained-state
limits; the production defaults remain one million / 512 MiB. Exhaustion never
returns checked approval.
