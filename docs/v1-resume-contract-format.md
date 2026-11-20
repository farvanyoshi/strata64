# Resume-contract format 7

This is the builtin verifier's evidence format, separate from instruction
encoding and concrete checkpoint/replay formats. It uses the architecture's
canonical UTF-8 JSON rules. No public certificate or contract parser accepts
supplied facts as authority. The producer and read-only APIs are described in
[v1-resume-contracts.md](v1-resume-contracts.md).

## Roots, binding and ordering

A handler contract is `{header,core,handler_pc,entries,resumes}`. Its SHA-256 hashes
the complete canonical bytes. Each entry is `{context,state}`. Each return is
`{context,issue_pc,EPC,alternate,source,target}`. State/source/target are lowercase
64-character SHA-256 hex strings referring to the immutable fact catalog.
Entries sort by context then hash; returns sort by context, issue PC, EPC,
alternate (false first), source hash and target hash. Duplicates are removed.
Handler PC is constant for one contract and contracts sort by nullable core scope then handler PC.

A derived host retry is `{header,kind,context,PC,source,target}`, with kind
`host-retry` and the same complete fact hashes. It is not a persisted claim or
an extra legal indirect target. Host contracts are derived from checked stopped
retry edges and exposed read-only; no input can introduce a host restart.

A fact is `{header,state}`; its SHA-256 hashes those complete canonical bytes.
Both headers have exactly these fields:

| Field | Value |
|---|---|
| `format` | `strata64-resume-contract` |
| `version` | 6 |
| `execution_content_version` | 2 |
| `execution_content_digest` | The derived execution-content identity |
| `state_model_revision` | 15 |
| `checker_revision` | 15 |
| `solver` | `builtin` |
| `tool` | `strata64-` followed by the Cargo package version |

The execution-content binding excludes claimed resume digests. Exact input
identity remains in the owning immutable evidence object, outside this payload.
STRATA04 persists only handler PC/digest pairs; fresh derivation chooses the
current format. Changing the format or analysis revisions invalidates old
claims. Unknown extra manifest fields still fail structural inspection.

Every array below is ordered unless explicitly described as a sorted set.
Context IDs are `[core,thread]`. PCs are syllable addresses. Numeric values are
unsigned JSON integers. Optional values use `null`; flags use JSON Booleans.
Register references are `[bank,index]`, with bank one of `scalar`, `vector`,
`predicate`, `branch`, `LC`, `EC`, `RRB`, `special`. References and arrays name
physical registers; RRB records the logical mapping separately.

## Common fact values

- An interval/congruence is `[minimum,maximum,stride]`, anchored at minimum.
- A countdown is `[minimum,maximum,residue_mask]`, retaining all modulo-64
  possibilities. Wait publication uses the same shape in service bytes; instruction
  delays, minimums and deadlines use core cycles.
- A value is `{range,poison,dependencies,affine}`. Dependencies are sorted mapped
  nominal issue labels. Affine is null or `[label,scale,numerator,anchor_scale]`,
  as defined below. Symbols are bank-scoped rational base names; integer values
  and residues are constrained by the separate range/congruence field. Numerators
  use canonical signed decimal strings without leading zeroes. Consistent base
  rename/translation and arbitrary nominal relabeling preserve canonical bytes.
- A footprint is `{space,starts,bytes,write,affine}`. Space is `DRAM`, `shared`,
  or `{kind:"local",core}` / `{kind:"instruction",core}`. Starts is an interval/congruence of byte addresses;
  bytes is width/envelope length. Affine follows the value encoding.
- Progress is `{confirmed,blocks,irreversible}`. Confirmed is an interval;
  blocks selects list-block units instead of bytes. Irreversible records possible
  external effects, never a promise of rollback.

Vector values are the verifier's conservative numerical/provenance facts. They
are not a replacement for four concrete 64-bit vector chunks in a future runtime
snapshot. Unknown vector numerics remain unknown with accurate dependencies and
poison.

## Complete joint state

The `state` object has `contexts`, `cores`, `ownership`, `mailboxes`, `stage`,
`phase`, `policies`, `control_applied`, `ownership_receipts`. It deliberately omits
the exact ELF identity, which would make the claimed digest circular.

Contexts sort by context ID. Each is
`{context,pc,entry,bank,execution,wait,suspended,special}`. Entry is `bootstrap`,
`control-flow`, `handler-after-drain`, `retry` or `alternate-quiet`. Execution is
`running`, `waiting`, `halted`, `faulted`, `double-fault`, or
`{kind,remaining}` where kind is `delay`, `draining`, `handler-fetch` or
`resume-fetch` and remaining is a countdown.

A bank is `{registers,resources,supervisor,handler}`. Registers contains:

| Field | Shape |
|---|---|
| `scalar`, `vector`, `branch` | 64, 32 and 8 values in physical-index order |
| `predicate` | 16 `{truth,condition,requirements,dependencies}` records |
| `LC`, `EC`, `RRB` | Two values and a mapping index |
| `exclusive`, `exhaustive` | Sorted predicate-index pairs |
| `pending` | Sorted `[register,remaining_cycles]` pairs |
| `ports` | Seven banks × seventeen distance buckets |
| `preparations` | Eight nulls or `{targets,age}` records; targets sorted |

Predicate truth is the false/true possibility bitset (1/2). Condition is null or
`{opcode,left,right,positive,pc}`, with physical scalar operands and decoded
comparison provenance. Requirements contains false/true condition arrays.
Dependencies are sorted mapped issue labels. Port banks are scalar,
vector, predicate bits, branch, LC, EC and RRB, in that order.

Resources contains `tags`, `DMA`, `stores`, `commit`, `commit_remaining`, `cache`,
`store_values`, `commit_values`, `ACT`, `ACT_possible`, `speculation`. Tags/DMA are arrays of sixteen/eight optional requests;
stores and commit are ordered footprints. Cache is null or
`{base,line,sets,ways,resident,absent,fresh,remote,occupied,pinned,dirty,busy}`: line sets are sorted; `remote` is sorted `[line,footprint]` possible backing records,
`occupied` is sorted `[set,upper_bound]` pairs with omitted zero entries,
and busy is sorted `[set,remaining_or_tag_held_marker]` pairs. ACT is an ordered
array of `{origin,destination,footprint,valid}`. Possible-valid destinations form
an independently checked sorted set. Speculation sorts by live issue order and
contains `{identity,load,slot,alias,bounds,checks,destination,footprint,checked,
bounded,recovered}`. Identity is the canonical ordinal issue label; raw order
magnitudes are intentionally omitted. Recovery follows checked CFG/data updates;
`recovered` never grants permission to publish an unresolved dependency.

A request is `{leases,bytes,extent,work,status,eligible,operands,identity,release,site,operation,
progress,action,order}`. Bytes is the maximum envelope; extent is the actual-size
interval. Work bounds external progress independently. Release is an optional
linear delivery-token reference, consumed at receiver publication; it is not an
operand rewrite or tag consumption. Status bits are pending/success/error (1/2/4). Operands retain the
decoded command's captured scalar values. Action is `ordinary`, `flush`, or
`{kind:"fill",line,sets}` with optional line and sorted sets. Order is a positive
ordinal rank among live requests in that bank. Raw allocation sequence magnitudes
do not affect the bytes. Operation is the exact catalog opcode name.

A wait is `{identity,pc,continuation,kind,destination,request,fence,original_budget,
deadline,minimum,outcome,failure,message,publication}`. Kind is `async`, `DMA`,
`mailbox` or `fence`; outcome is `pending`, `success`, `external` or `deadline`.
Request/failure are optional nominal references, fence is a sorted reference set,
and message is optional. Original budget and deadline are null in F. No field
grants a new budget when execution is suspended or repaired.

A suspension is `{pc,origin_pc,handler_entry,bank,execution,wait,cause,failure,
discarded,retryable,resume_entry,drain}`. Origin PC and original handler entry
remain immutable; PC is the pending restart location. A host stop has null
handler entry. Cause uses architectural numeric codes. Failure is null or
`{identity,DMA,tag,site,wait_pc,operation,bytes,max_progress,progress}`.
Discarded is an ordered history of
`{identity,DMA,tag,site,discard_pc,operation,bytes,max_progress,status,progress}`.
These records outlive released tags without becoming live leases or replay rights.

Special facts are `{TVEC,EPC,retry,alternate,irq_mask,irq_may,irq_must,budgets,
selector}`. Budgets has four entries, and selector is optional. Writable TVEC/EPC
cannot rewrite the immutable dispatch/fault origins above.

Cores appear in physical order as
`{known_words,pending_words,partition_words,owner,cursor,ports,DMA_available,DMA_cursor,commit_used}`. Owner is optional;
ports uses the same bank/distance order, and commit_used has four context flags.
`DMA_available` is an exact byte count when a response can use it in the
current boundary. A null count permits any profile-valid remainder when
further arrivals cannot observe it. Concrete captures retain the actual
count and bind it to the repair; the next fixed phase resets the capacity.
Ownership retains deployment order with `{core,base,bytes,kind,state}`. Kinds are
`stack`, `arena`, `globals`, `cache`, `trap`, `owned`; state is `unknown`,
`{owned:context}` or `{from,to,request}`. Mailboxes sort by destination and hold
`{context,messages}`; messages are FIFO `{identity,sender,value}` records with
optional sender. Stage is `advance`, `fixed`, or a single-field object keyed by
`issue`, `external`, `latch`, `interrupt`, `publish` with its core/context index.
Phase is the actual four-way core phase. Policies are sorted strings, applied
control intentions are sorted indexes, and ownership receipts are sorted nominal
references.

## Nominal identities and authority

Request identity definitions are visited in deterministic context/physical-bank/tag
order, then saved discard/failure records and waits, destination/FIFO mailbox
order, and declared ownership order. Repeated references share one label.
Reference sets sort after mapping. These labels are not hardware generations;
a concrete matcher must establish a consistent correspondence to actual requests.

Speculative origins have a separate bank-local nominal namespace. Their ordinal
issue order defines canonical labels; both records and reference sets sort after
mapping, so reversing raw label magnitudes does not change bytes. Origin
relationships remain in suspended banks. Privileged raw trap-window reads do not
transfer user ACT authority into the separate handler bank; repaired user state
still requires the complete resume contract.

All encoders destructure their records completely and match enum variants
explicitly. Proposed states pass structural and inductiveness checking before
encoding. The same shared budgets charge identity mapping, serialization,
hashing, catalogs and retained edge records. A matching metadata digest validates
that claim only. Checked recovery permissions and concrete matching are described in
[v1-runtime-resume.md](v1-runtime-resume.md). Runtime adapters, installation
transitions and full image approval remain separate gates.

Format 4 also encodes `known_words` and `pending_words` on each core as sorted
`[byte_address,value]` pairs. Pending values publish only at the fixed boundary.
Messages include `{identity,sender,release,value}`. Ownership is unknown, owned,
transferring, released or acquired, retaining producer/receiver/request identities.
All of these fields participate in canonical nominal reference labeling. They
cannot be omitted when matching a repaired joint state.

## Format 5 additions

Affine records are `[label,scale,numerator,anchor_scale]`: both scales are positive;
the signed decimal numerator encodes `offset*anchor_scale-anchor_offset*scale`.
This retains rational relative offsets under a consistent base translation.
Dependencies refer to bank-local nominal issue labels, not bundle PCs. Origin
definitions bind load PC, slot, ordinal issue order, physical destination, alias
kind, captured footprint, checked/bounded/recovered flags and sorted bounds/check
witness PCs. Labels follow live issue order; canonical encoding does not invoke
inference normalization.

Predicates add `requirements`, two arrays of condition records for false/true
outcomes. Scalar writes and repairs invalidate conditions on the old operands.
Resources add ordered `store_values`/`commit_values`, matching their footprint
arrays, and `ACT_possible`, the sorted possible-valid destination set. Every ACT
record also binds its nominal origin. Concrete captures must specify actual ACT
validity rather than a union of alternatives. Cores add sorted `partition_words`
for precision-only saved-counter cells; checked known/pending word values remain
separate and participate in partitioning.

These additions invalidate earlier persisted digests without changing instruction
encodings or annotation schemas. The [B/E contract](v1-be-completion.md) describes
their transitions and conservative limits.

## Core/image deployment extension

Step 4 uses model 10, checker 12, execution-content format 2 and contract format 6.
Program, annotations, physical-origin instruction references and handlers select
the assigned core image. State identity, resources and contract alternatives bind
the whole deployment. Joint handler records carry a core key; legacy shared-image
records carry null. Old persisted contracts must be regenerated and all members
rechecked. See [the Step 4 contract and evidence matrix](v1-approval-design.md).

Checker 13 additionally derives DoubleFaultStop requirements from sealed terminal
states. See [the final audit](v1-final-acceptance.md); regenerate persisted claims.

Model 11 includes the Data cancellation path for overlapping active local
accesses in one bundle. Regenerate persisted resume claims when changing from
model 10. Checker 13 and contract encoding format 6 are unchanged.

Model 12 preserves predicate reduction dependencies and rejects incompatible
writes to a reduced pair. It omits unused operand dependencies for tbit and
inactive unc compares. Regenerate claims when moving from model 11.
