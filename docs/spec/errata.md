# Architecture 1.0 implementation errata

These corrections resolve contradictions discovered while implementing the shared
V1 foundation. They do not reinterpret legacy experimental binaries. The catalog
binds the updated normative document bytes, so V1 identities change explicitly.

## E-001 — four wait budgets

There are four configurable wait budgets: async, DMA, mailbox and fence. Trap
service has no hidden fixed-duration budget. Handler instructions and suspended
wait retry overhead consume explicit modeled cycles. The former reference to a
fifth trap-service-return budget had no register, deployment field or behavior
and is removed.

## E-002 — cycle boundary and external eligibility

At boundary c, in this order:

1. Publish fixed-latency effects due at c from previously accepted bundles.
2. Service external events eligible at c, ordered by core/context/request sequence.
3. Latch wait success/error/deadline outcomes, including interrupted waits.
4. Recognize eligible interrupts (commit may defer recognition).
5. Publish successful wait completions that were not suspended/interrupted.
6. Select contexts and snapshot/validate/issue each core's bundle.

Newly issued external requests become eligible no earlier than boundary c+1.
An external delay of zero therefore still cannot linearize before issue has
completed. A response eligible exactly at a deadline wins over deadline failure.
A simultaneous interrupt suspends consumption/publication of that successful
wait; the latched success is retained for retry, rather than losing its deadline.
Different cores snapshot their issue inputs before any new issue effects publish.
Instruction issue/fault tie breaking within a bundle remains M/I/F/X/B order.

## E-003 — handler resume contracts

The one-cycle return fetch supplies the interrupted wait's minimum retry cycle.
At its completion, publish an already-latched result at that boundary; do not
renew a one-cycle wait minimum after fetching. A later original deadline or
unfinished publication still delays the result normally. This clarifies the
`max(1, remaining)` rule in memory.md without extending the original deadline.

A resume contract is the deterministic canonical serialization of the verifier's
abstract entry facts at a bundle start, including register/mapping constraints,
resource/tag/lease state and control provenance. Its digest is derived by the
verifier; persisted input cannot introduce facts. On precise fault drain, pending
readiness constraints may be strengthened to ready, but their bound physical
results must have completed. A repair/resume must satisfy all remaining entry
facts at EPC, including checked value ranges and suspended resource identities.
Resume validation rejects incompatible repairs rather than bypassing verification.
Handler entries use their own clean register bank; suspended user resources do
not become handler resources. Retry and explicitly authorized quiet alternate
EPCs are separate cases. These contracts do not establish source-language memory
safety or exact call nesting.

## E-004 — canonical JSON string encoding

Canonical metadata uses literal UTF-8 for non-ASCII Unicode scalar values, keys
in Unicode scalar lexicographic order, and no optional whitespace/BOM. Quote and
backslash use backslash escapes; the five short control escapes b/f/n/r/t are
used where applicable. Other U+0000..U+001F characters use lowercase four-digit
Unicode escapes. Slash is not escaped. Surrogate escapes may be parsed as JSON
input but cannot appear in canonical wire output. Integer values use unsigned
base10 without leading zeros; negative, fractional and exponent forms are not
part of V1 metadata schemas. Object keys are unique. Canonical metadata therefore
has one exact byte representation, not multiple equivalent hash inputs.

## E-005 — deployment ordering and trap-stack ownership

Deployment ranges are ordered by (core,thread,kind,base), with kinds in the
published stack/arena/globals/cache/trap/owned order. Duplicate range keys and
identical repeated proof records are rejected, rather than allowing ambiguous
resource descriptions. Each enabled context declares exactly one nonempty,
32-byte-aligned user stack and its trap range. Context k's trap stack occupies
[LS_bytes-(k+1)*trap_bytes, LS_bytes-k*trap_bytes). All four trap ranges remain
reserved even when some contexts are disabled. Nontrap ranges may not enter that
reserved top region. These are loader ownership declarations, not an implicit
MMU or automatic stack-pointer initialization.

## E-006 — initial STRATA04 container details

The ABI identifier is `strata64-baremetal-v1`. Region IDs are unsigned32-bit
integers, unique and increasing; PT_LOAD headers correspond to that region order.
Region privilege is integer0(user) or1(supervisor). Physical and virtual ELF
segment addresses are equal in the specified ELF windows. Code uses flags R|X
and no zero-fill tail; data uses R or R|W and hashes the complete p_memsz bytes,
including its zero-fill tail. The note uses R,alignment4,zero addresses and equal
file/memory sizes. Load segments retain4096-byte file alignment. ELF header/table
sizes are64/56/64, with8-byte-aligned table offsets. Extended section numbering
and dynamic/interpreter headers are not part of this initial format.

The nonallocated section set is section0 plus `.strata.proofs`,
`.strata.deployment` and `.shstrtab`; section0 is all zero. Metadata sections use
SHT_PROGBITS,flags/address/link/info/entsize0 and alignment1; `.shstrtab` uses
SHT_STRTAB with those same attributes. All file structures are disjoint and
unnamed padding bytes are zero. Unknown additional sections are rejected in
this initial format; debug-section support needs an explicit container revision.
The installer has a16 MiB total materialization budget across all regions and
a separate16 MiB complete-permission-bitmap budget,as well as the16 MiB file-size bound; exceeding it is a host loader limit,not an architectural fault.

An overlay references an existing code-region ID and has that region's byte size.
Its global source is a bounded DRAM/shared-scratchpad byte range. Entry targets
are only claims within the destination interval: actual bytes and bundle starts
are verified at installation. Overlay declarations grant no executable or return
permissions, and an inspected image never constitutes execution approval.

## E-007 — atomic mailbox errors and staging offsets

`ifetch` captures an instruction-store byte offset in rd, a global source byte
address in ra and a byte count in rb. This removes an operand-unit ambiguity;
control-flow PCs remain syllable offsets. Successful staging is never executable.

Mailbox enqueue is an atomic fabric operation. Its terminal error may preserve
a complete eight-byte enqueue, as specified in memory.md B1. Delivery cannot be
rolled back when the sender later consumes an error. Zero progress establishes
no enqueue; an eight-byte confirmed prefix establishes enqueue, not reception.
This makes the general irreversible-external-progress rule explicit for sends.


## E-008 — checked native return targets

A checked exact b0 value narrows the verifier's successful return edges to that
continuation when it belongs to the decoded legal set. An exact value outside
the set takes the fetch-fault edge. When b0 is imprecise, the verifier checks
every legal continuation and retains possible fetch failure. Runtime return
membership checks and the encoded ABI retain their existing behavior.
