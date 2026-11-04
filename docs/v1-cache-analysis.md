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

This increment does not close Area A or C. Remote receiver grants and checked
handoffs, fuller dirty-victim/progress outcomes and the remaining instruction
families still require their own positive and adversarial evidence.
