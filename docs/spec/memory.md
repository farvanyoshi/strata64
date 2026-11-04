# Memory and asynchronous protocols

## G1. Address spaces, ownership and ordering

Local instructions use byte offsets0..LS_bytes-1; instruction targets use
syllable offsets0..IS_bytes/4-1. Global addresses encode region[63:60]: 0 DRAM,
1 shared scratchpad, 2 remote local store. Other regions are invalid. For0/1,
bits59..0 are byte offset. For2, bits59..48 are core ID,47..46 context owner,
bits45..32 zero, bits31..0 local byte offset. Mailbox routing uses a separate
integer `core_id<<2 | context_id`, with all higher unused bits zero. Boot exposes
actual core count and DRAM size in the profile. There is no address translation,
implicit local/global alias or memory-mapped I/O window in v1; platform I/O uses
supervisor service outside portable execution. Byte address0 is valid memory;
source languages may reserve it for null by ABI convention.

Local loads sample bytes at issue; stores become visible at their latency-one
boundary. All operations in one bundle see the same pre-issue snapshot.
Two active local accesses whose byte ranges overlap are illegal if either writes,
including gather lanes, base updates' data accesses, speculative stores and cache
data aliases. Read/read overlap is allowed. Static proof of disjointness or
mutually exclusive guards suffices; otherwise a bounds/overlap check at issue
faults Data before effects. The verifier proves scheduling, not general memory
safety. A program cannot use an unresolved same-bundle store/load order.

All local visible writes invalidate every overlapping ACT record in every core
context, including DMA publication, trap repair and cache stores. There is no
coherence with shared/DRAM memory or with another core's cached copy. Local
ownership must be handed off explicitly. Normal local accesses must respect DMA read/write leases, cache fill leases and
speculative commit leases: read leases exclude writers; write leases exclude
all other accesses. Conflicts fault Resource instead of stalling a pipeline. The verifier
requires range/lifetime proofs when it can establish them and otherwise rejects
such schedules; range metadata is checked as proof input, not trusted authority.
Unknown global accesses do not become implicit local loads.

Each context numbers its global requests, DMA commands and sends in issue order.
A global operation is atomic at its stated width and linearizes at one external
service event. A global64 load/store/atomic requires8-byte alignment; invalid
address/alignment/poison is detected at issue. Global stores return zero through
their async tag. amo.add returns the old64 and writes old+rb modulo2^64;
amo.swap returns old and replaces with rb; amo.cas compares old with the L-named
expected register, returns old and writes rb iff equal. No implicit success
predicate. Requests of one context linearize in issue order; cross-context/core
order is the explicitly modeled fabric arbitration order. Reference ties at the
same event cycle break by (core,context,request sequence). Actual fabric order
must be replayable, but concurrent races need not be deterministic across runs.
An async read samples the value at external linearization, not secretly at issue.

`fence` waits for all previously issued own operations to complete and establishes
an acquire/release sequence boundary for subsequent operations; it retains tags
and does not publish inbound DMA data/cache lines or consume load results.
It cannot replace dma.wait/ldg.wait. Success of a wait implies that request's
external effects precede subsequent own operations. There is no speculative
global store or hardware inter-core cache invalidation. Atomic operations do
not automatically flush or invalidate local/software-cache copies.

## W1. Tags and explicit waits

Async tags t0..t15 and DMA tags d0..d7 have states free, pending, completed(value),
error(code). Each reservation increments a nonwrapping conceptual generation;
late completions carry owner+generation and cannot match a reused tag. Reuse
before successful consuming wait or supervisor discard faults Resource. Tag
operands are immediate indices, not general registers. ldg.async, stg, atomics
and mbox.send use async tags; all DMA, cache-fill/flush and ifetch use DMA tags.
Issue consumes one M slot and one cycle without waiting for capacity: a binary
must prove free capacity, otherwise it is rejected/faults rather than stalling.
Zero-byte transfers reserve a tag and complete successfully, with no memory touch
or address-range check; scalar parameter poison is still rejected. A zero row
count or zero blockbytes similarly avoids reading a list or computing endpoints.

All waits, fence and mailbox receive are standalone, unguarded bundles. A wait
has a logical issue/start cycle c and is accepted exactly once on completion;
its destination is not visible before that boundary. In F, completion duration
D=max(1,e-c), where e is the earliest cycle at which the response **and any
required staged publication service** can be complete. Complete by start means
D=1. Result is visible at c+D; the next bundle may issue there (or at its next
fixed-thread/owner opportunity). Each context has a dedicated scalar wait-result
write path in addition to fixed-pipeline writeback ports. Thus completion may
update its blocked context while another context issues; this is completion of
the earlier wait, not a second newly issued bundle. In T, D is configured W>=1 for that wait class starting
at **this execution of the wait**, even when the tag was already ready. An early
response remains invisible until c+W. A response not available by c+W records
Deadline at that boundary, cancels wait effects and stops that context for
supervisor recovery. Completion exactly at c+W meets the deadline.

Wait configuration has four64-bit budgets: async, DMA (including cache/ifetch),
mailbox and fence. Trap service has no implicit duration budget (erratum E-001). W must cover transfer size, explicit publication service and fabric
worst case for the deployment. Default600 is a simulation choice, not proof of a
physical DRAM bound. Zero budgets are rejected, unlike the prototype's historical
normalization. No byte/data result is exposed on deadline failure.

External failures are recorded in the tag, then reported at the consuming wait
(or fence for any preceding error). The saved fault identifies the failing tag,
generation and whether external writes may already have happened. Tags are
unchanged by failed waits/fences; retrying never reissues their command. A
supervisor may discard a completed/error tag with tag.cancel after inspecting
side effects; it frees the tag/leases and drops unpublished inbound staging,
restoring any retained cache victim state rather than installing partial data; cancellation of pending work is illegal. A service may skip a failed
wait by explicitly repairing its result/PC; it cannot promise rollback of completed
external stores/DMA. Deadline and external-write errors are nonretryable by
default; only a documented supervisor recovery can resume. This qualifies the
PDF's assertion that every fault is known at issue: local faults are, external
completion errors are necessarily deferred to waits.

Interrupting a wait suspends architectural result publication/consumption but
retains original start/deadline and generation; re-entry resumes that same wait,
never grants a fresh W. Core cycles in the handler count toward the original
response deadline. At that deadline latch response-success or Deadline even
while suspended. A response that met it does not become late merely because
the handler returns later. On resume, remaining wait duration is max(1,original
completion boundary-current cycle); an already-latched error faults before
result exposure. The one-cycle return fetch supplies that minimum retry cycle;
it does not renew another delay at fetch completion. Handler instructions and this retry cycle add explicit overhead
to interrupted execution; the exact W-duration promise describes uninterrupted
waits. Handler state is separate as specified in system.md. Early response data
is not readable by user debug/control instructions.

## D1. DMA operations and leases

The catalog defines fixed register operands, so no variable-size descriptor must
be read synchronously at command issue. Every command is unguarded. All scalar
parameters and descriptor-named scalar registers are captured at issue and must
be unpoisoned. Counts/lengths are unsigned; multiply/add range checks use exact
integers. Maximum transferred bytes is16 MiB in the reference, further bounded
by actual source/destination spaces. Byte alignment is permitted for DMA; there
is no implied overread or overwrite beyond the requested range.

- dma.get: global source ra -> local destination rd, rb bytes.
- dma.put: local source ra -> global destination rd, rb bytes.
- dma.copy: global source ra -> global destination rd, rb bytes. Overlap has
  memmove snapshot semantics; read all logical source bytes before changing any
  overlapping destination bytes. Separate transfers have no shared snapshot. Global DMA writes linearize as
contiguous chunks of at most32 bytes in transfer order; list/row boundaries may
shorten chunks. A chunk is atomic at its fabric event; a whole transfer need not
be atomic. Confirmed byte/block progress survives errors.
- dma.get2d: local destination rd, global source ra, row count rb; L selects
  rowbytes and signed64 global stride registers. Destination rows are packed.
  Row j copies [global+j*stride, +rowbytes) into [local+j*rowbytes,...).
  Negative strides are valid when every row range is valid. Zero rows/rowbytes
  touch no bytes. Total bytes/endpoint checks cannot wrap. Source row overlap is
  allowed; destination rows cannot overlap because packed.
- dma.gather/scatter: rd is local payload, ra is local list of rb unsigned64
  global addresses, L selects a blockbytes register. Gather copies fixed-size
  blocks in list order into packed local bytes; scatter reverses the direction.
  Engine reads list asynchronously under a read lease. Duplicate scatter targets
  are applied in list order (later blocks win). Gather duplicates are allowed.
  List and payload must not overlap when either is written. List entries are
  validated by the engine; invalid entry produces a tag error, never a fast-path
  hidden stall. External scatter may have a committed prefix on error; tagged
  status reports the exact count of fully completed blocks.

Issue-time computable local ranges are checked before reservation. A local
source/list has a read lease and destination a write lease until dma.wait
success/discard. No ordinary write can alter a leased source, and no ordinary
access can observe a leased destination. Local source/destination on the same
transfer may not overlap (global dma.copy supplies memmove). Cross-command
conflicting leases are rejected unless externally ordered and disjoint. Inbound
payload is logically staged and becomes visible atomically at successful
**dma.wait**; receiving data early does not invalidate ACT until publication.
An implementation may use shadow storage or write an inaccessible leased region,
but must preserve committed debug/checkpoint views. Outbound global effects may
occur before wait and are never rolled back. dma.wait releases leases on success.

The reference DMA service provides32 bytes per core cycle independent of M0/M1,
with deterministic round-robin arbitration over active owner/tag order. Exact
external events remain explicit inputs. Publication requires ceil(bytes/32)
reserved service cycles (zero requires zero), included in the wait's deadline;
never an implicit register-pipeline stall. A four-context core also reserves one
8-byte commit service opportunity per context per cycle on the explicitly
multi-pumped service path, in addition to those32 DMA bytes. Thus preserving
both M slots and DMA during commit requires substantial SRAM service capacity;
a physical single third port without these reservations is insufficient.
An FPGA that cannot supply this must publish a different profile and reschedule,
not claim the full reference timing. DMA requests to a remote local store require
an ownership grant and no conflicting lease at the receiver. Grant failures
report through the tag. Software may not race ordinary remote accesses with DMA.

## C1. Software cache

sc.cfg ra,rb reads base and packed configuration: log2(line bytes) bits0..3
(6..10), log2(sets) bits4..7 (0..11), ways-minus-one bits8..9 (0..3), policy
bit10 (0 round-robin,1 LRU), enable bit11; bits12..63 zero. Disable requires
bits0..10 zero, base zero, and clean/idle state. Enabled entries=sets*ways<=2048;
data bytes=entries*linebytes must fit LS, base aligned to linebytes. Configuration
is standalone and quiet, all tags free/epoch closed, old cache clean/unpinned,
no pending writes. It invalidates old tags and resets replacement state. The
program must reserve that LS range from raw accesses except deliberate cache
management under supervisor control. Aliases across contexts/configurations
are invalid deployment metadata, rejected by the loader.

line=floor(global address/linebytes), set=line mod sets, tag=floor(line/sets),
data offset=base+(set*ways+way)*linebytes+intra-line offset. A line never crosses
a global region boundary. Word/dword accesses require4/8 alignment and cannot
cross the line. Invalid/poison addresses fault even on miss. Tags contain full
global line identity, valid/dirty/pinned, fill lease and replacement age.
sc.ldw is zero-extended32, sc.ldd raw64. Lookup takes four cycles hit or miss;
hit writes data and pMiss=0; miss preserves destination **and its poison/ACT
identity**, sets pMiss=1, and moves no data. sc.st writes low32/64 and dirty on
hit; miss writes nothing and sets pMiss=1. Store poison faults even on miss.
False guard performs nothing. A hit update becomes visible at c+4. The same
set is reserved for four cycles; parallel different-set lookups are allowed.
Same-bundle same-set lookups are forbidden unless guards exclude one another.
Pin/unpin/invalidate take a one-cycle reservation of the same set; they cannot
bypass a pending lookup/fill reservation. Configuration/flush reserve all sets.
Compiler/verifier must prove set disjointness or schedule four cycles apart;
there is no runtime bank-conflict stall.

LRU initially orders ways0..ways-1, least→most recent; successful hit/fill moves
its way to most recent. A miss alone does not update replacement. Round-robin
starts pointer0, advances to chosen victim+1 mod ways only on completed fill;
hits do not change it. Victim selection: lowest invalid unpinned way first;
otherwise least-recent unpinned or next unpinned from RR pointer. If none exists,
Resource fault. Ties use lowest way. sc.pin requires a resident line and no other
pinned way in that set; missing line faults Resource. Pinning an already pinned
line is a no-op. sc.unpin missing/unpinned is a no-op. At most one way per set
may be pinned; a one-way pinned set can reject unrelated fills.

sc.fill ra,dK reserves the set and a DMA tag, snapshots victim selection, writes
back dirty victim before requesting the new full line. A resident unleased hit
is a tagged no-op, not an implicit refresh. A leased/reserved set cannot be
accessed until the tag is consumed. At successful dma.wait, install new clean
line, update replacement, release set and invalidate overlapping ACT identities.
A failure preserves the old valid data/tag (dirty may be cleared only after its
writeback was confirmed). It never grants access to partially filled data.
sc.flush dK walks all sets/ways in index order, writes dirty lines, and clears
each dirty bit only on confirmation; tags remain resident. Entire cache leased
until wait; failure reports committed prefix. sc.inv ra drops one clean unpinned
resident line, no-op if absent; dirty/pinned/reserved line faults Resource.
No operation silently evicts or writes back without its explicit command.
Raw LS writes into a configured cache region are rejected for user execution;
supervisor repair invalidates the corresponding tag and requires explicit dirty
recovery. Speculation may use sc.ld (lookup only), never sc.fill before its checks.

## S1. Poison and alias speculation

ld.s suppresses address/alignment **access** faults into result=(zero,poison=1)
at latency3, but a poisoned base still faults Poison. Successful result clears
poison. ld.a is an ordinary eight-byte load that also records physical destination,
byte address,width8 and identity generation in ACT. ld.sa combines both; failed
speculation creates no valid ACT record. ACT allocation occurs logically at issue;
readiness still prevents early consuming the value. Full ACT evicts oldest
insertion (slot order breaks same-bundle ties); this causes later failure, not a
hardware stall. Re-recording the same physical destination replaces its identity.

An overlapping local write invalidates all corresponding ACT entries at the
write's defined visibility boundary, and st.s invalidates at buffering even before
commit. Commit publication invalidates again, including loads issued after the
buffered store. rd writes/repair invalidate its identity as specified in I2.
chk.a branches if data poisoned, record absent or invalid; chk.s tests poison.
Neither consumes the record. ld.c verifies destination identity **and requested
address/width**. On valid match it preserves data, poison and record but reserves
latency3 readiness; otherwise reloads and creates a fresh ACT identity. Changing
the address cannot incorrectly validate a stale record. All local loads,
including ld.a/c/gather, forward SSB bytes newest overlapping store per byte.
Post increments are forbidden on speculative forms to avoid ambiguous recovery.

ACT is local alias validation, not global coherence, a bounds proof or a guarantee
that a value remains invariant after a check. Hoisted secret-dependent dependent
loads across unproved bounds checks are forbidden in a verified speculation
region; see system.md for the precise scope of the verifier's security guarantee.

## S2. Store epoch and fixed commit

First st.s opens the one context epoch. Up to16 entries each contain address,
width8,data,sequence. Every source and address must be unpoisoned and valid when
buffered. Appends visible to forwarding at c+1; a same-bundle overlapping load
is disallowed. Disjoint two-slot appends order M0 then M1. Ordinary stores, DMA/
cache/global commands and cache writes are prohibited in an open epoch; local
loads and ordinary arithmetic may execute. No nested epoch or memory rollback
of register computations. Buffer overflow is rejected/faults Resource.

sabort drops all entries at latency1. scommit closes/snapshots the epoch and
publishes it after exactly16 core cycles, including its issue cycle boundary
convention (result visible at c+16). Entries drain in issue order, one per
context-reserved commit service per cycle; empty/short epochs still consume16.
The union of written byte ranges is leased against all other observers until
publication; a conflicting access faults Resource rather than observing partial
data. Program ownership proofs must exclude such conflicts. Overlapping entries
use later-store-wins byte order. ACT invalidation at publication is mandatory.
The issuing context may execute integer/vector/control work but no memory
operation until publication. All quiet points wait for publication. Interrupts
are delivered only before commit issue or after its complete publication; no
half-committed architectural checkpoint exists. A prior commit still publishes
when a later nonmemory bundle faults and drains. Commit cannot fail after issue
under ordinary valid-RAM execution; uncorrectable RAM/fabric failure is terminal
machine check and not a retryable precise instruction fault.

scommit/sabort may be individually predicated. The PDF's two-op complementary
pair in one bundle is legal when proven exclusive, with no other operations in
that bundle. Otherwise they are standalone. Guard false consumes one cycle with
no epoch change. Aborting does not resurrect invalidated ACT entries. Since
commit is16 cycles, the complete reference drain bound is16, **not six**.

## B1. Mailboxes and release/acquire

Each context has one16-entry FIFO of64-bit payloads plus sender identity/sequence
in supervisor diagnostics. mbox.send captures payload/destination and an async
tag at issue; if receiver queue is full delivery waits in the external request,
not in the issuing pipeline. It linearizes after every older own global request/
DMA has completed externally (release). Delivery order is fabric order, with
per-sender FIFO. A receive is a wait that pops the oldest delivered payload and
returns it unpoisoned at the defined F/T boundary (acquire). Interrupt/retry never
pops twice. Empty T receive at deadline raises Deadline and leaves the FIFO alone.
A send ACK means enqueued, not consumed; wait on its tag returns zero.
Enqueue and its terminal tag status are recorded by one fabric event. Enqueue
is atomic: external-error progress is either zero bytes (no enqueue) or eight
bytes (the payload was enqueued despite the reported error). An enqueued message
survives that error and may already have been consumed when the sender waits.
An error never retracts delivery; software must not blindly replay a send whose
confirmed prefix is eight bytes.

For ownership transfer: producer completes dma.put/get-to-remote as appropriate,
waits its tag, sends the object identity, consumer receives, invalidates any
stale software-cache copy and explicitly loads/stages data. A mailbox message
alone does not flush a cache, copy bytes or change protection tables. Data races
outside these protocols have fabric-order-dependent values; deterministic single-
thread scheduling does not make shared-memory races deterministic.
