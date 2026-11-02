# Machine and execution

## M1. Reference machine

A core issues at most one bundle per physical core cycle: M0/M1, I0/I1, F0/F1,
X and B (eight operations). There are four contexts, 512 KiB data local store
per core, 128 KiB instruction store per core, 32 MiB shared scratchpad per chip,
and a separately sized DRAM window. The software-cache default is 128 KiB,
512 sets × four ways × 64 bytes. It occupies local-store data, not extra data RAM.
Each context owns 2,048 tag entries; configurations of contexts sharing local
store MUST use disjoint cache regions. Local store is physically shared by the
four contexts of a core, not four private 512 KiB copies. Ownership is a software
obligation. Each context's ACT observes every visible write to that local store.

All architectural data memory and instruction syllables are little endian.
Bytes are eight bits. r values, addresses and counters are 64-bit unsigned bit
strings; signed interpretations are two's complement. Address calculations use
unbounded integers for bounds checks and MUST fault rather than wrap a range
across an address-space boundary. Integer arithmetic alone wraps modulo 2^64.
No implicit unaligned emulation, TLB, data cache, prediction or dependency stall
is permitted. Explicit instruction buffers do not change scheduled timing.

## M2. Context state and reset

| State | Reset | Meaning |
|---|---|---|
| r0..r63 + one poison bit each | zero, clear | r0 reads zero/unpoisoned; writes discarded |
| v0..v31, 256 bits + poison bit | zero, clear | lane zero is least significant bits |
| p0..p15 | p0=1, others=0 | p0 immutable; p1 ordinary predicate |
| b0..b7 | zero | syllable addresses, not byte addresses |
| LC, EC, RRB | zero | 64, 64, 6 bits respectively |
| preparation slots | invalid | eight target bundles, PC, generation, age |
| loop buffer | invalid, disabled | 128 syllables, full-PC tags |
| ACT, SSB, async and DMA tags | empty | 32, 16, 16 and eight entries |
| cache tags/configuration | invalid, disabled | explicit sc.cfg enables it |
| PC | verified entry | physical syllable index in instruction store |
| MODE | F, switch-on-wait, interrupts off | bit layout in system.md |
| privilege | supervisor | explicit boot transition into user code |
| trap state | empty | one suspended context per context; double fault stops it |

CYCLE is a core-wide modulo-2^64 counter, zero at core reset, incrementing on
every enabled core clock, including idle, fetch startup, bubbles, waits and
drains. A loader/debugger freeze stops the architectural clock; wall time spent
servicing a stopped model is not modeled time. A separate per-context ISSUE
counter counts accepted bundles, including wait completion once, not faulting
bundles or bubbles. Measurements MUST state whether startup and handler cycles
are included. Latency comparisons use conceptual unbounded cycle numbers, not
wrapping CYCLE subtraction.

Whole-context checkpoints include poison, predicates, branch registers, LC/EC/
RRB, ACT insertion order, SSB, every tag's generation/status/data, cache tags and
replacement order, preparation generations/ages, loop-buffer tags/data, wait
start/deadline, mode, PC and trap state. Restoring only ordinary registers is
not a restart. Reset/replacement requires no outstanding externally visible
requests; it may not discard live writes. A halted context is distinct from a
reset context. Reset initialization does not promise that local/global RAM is
zero: boot initializes data it reads. ECC/uninitialized-memory diagnostics are
platform errors, not random defined program values.

## M3. Encoding and canonical decode

Every operation starts with S[31], class[30:28], qp[27:24], opcode[23:18],
rd[17:12], ra[11:6], rb[5:0]. Classes 0..4 are M,I,F,X,B. Class 5 is L;
6/7 are illegal. L's low 28 bits are payload, not register fields. S terminates
a bundle, including when set on its last L. Only the last syllable has S=1.
Every L immediately follows its owner or the owner's first L. S on an operation
followed by L is malformed. A leading/orphan L is malformed. Operations are in
M,I,F,X,B order; first operation of a class uses that class's first slot.
Maximum eight operations, twelve syllables, four L total per bundle. Slot limits
apply even to false guards. No branches into interiors, L syllables or padding.

Formats and reserved fields are defined in instructions.md and isa.json. Any
field not assigned by that format is zero. Vector indices encoded in six bits
MUST be <=31; b indices <=7; p indices <=15. Extended immediates concatenate
low bits first, then sign-extend: imm6 + one L = signed34; +two L = signed62.
An assembler may retain redundant sign-extension L words; the decoder accepts
them within the format's maximum. Descriptors are unsigned bit fields, never
sign-extended. Only explicitly described formats accept them. No descriptor is
also a long immediate. Values outside signed62 require multiple instructions.

Direct branches use signed18 syllables relative to the **end of the containing
bundle**, range -131072..131071 syllables (-512 KiB..512 KiB-4 bytes).
Checks retain rd and signed12. bprep retains rd=bK and signed12 plus optional
one L -> signed40. An assembler reserves that L for symbolic bprep, without
link-time relaxation. Absolute addresses are held in branch registers. All
targets refer to verified executable bundle starts in the current image epoch.

The two published operation words are unchanged:
`add r5=r3,r4` with S=1 is `0x900050c4`; `(p3) vfma.f32 v8+=v1,v2`
with S=0 is `0x23408042`. The latter is an operation word, not a standalone
terminated bundle. All unassigned opcode numbers remain illegal. Capacity is
checked separately for each 64-entry class; typed F operations use descriptors
rather than one opcode per type.

## M4. Timing and reservations

Issue at c captures all reads from the start-of-cycle snapshot. A result of
latency L is written at the end of c+L-1 and readable at c+L. An operation may
not read an older value of a pending destination (LEQ). Physical destinations,
including poison and ACT identity, are bound at issue using that snapshot's RRB.
Later rotation cannot redirect a writeback. r0 writes need no writeback port and are excluded from destination hazards;
their instructions still execute and can fault.

A fixed-latency result cannot appear architecturally early. Each slot accepts one
operation per core cycle unless its catalog reservation says otherwise. All
reference arithmetic pipelines, including gather, FP and crypto, have initiation
interval one. Reference writeback budgets per cycle are nine scalar, five
vector, eight predicate bits, three branch registers, and one each LC, EC and RRB.
A multi-destination operation reserves every destination at its listed latency;
post-increment's base update occurs at latency one, independently of load data. Stores
reserve two 32-byte local write paths, not register ports. Compare reductions
share one predicate-pair write after combining. Each context additionally has one dedicated scalar wait-completion port;
nonlocal responses publish only through it at the explicit wait boundary.
Standalone waits exclude same-context conflicting issue, and different contexts
do not steal fixed-pipeline ports.
Nine scalar ports cover two post-increment scalar loads plus two I, two scalar
F and one scalar X result streams; five vector ports cover two M,two F and one
vector X. Three branch ports cover two I bset plus B bprep. A profile must also
describe local/DMA paths, per-set cache exclusions and
nonpipelined control state reservations. The verifier checks future writeback
collisions across all reachable paths, not merely issue-slot usage.

Conservatively, a new write to a physical destination cannot issue until its
previous write is readable, even if their completion order would be safe. This
is a deliberate restriction of PDF LEQ to simplify precise restart. Same-bundle
RAW reads old snapshot values, so swaps are legal. Same-bundle WAW is illegal
except writes proved mutually exclusive from complementary guards, or the
explicit homogeneous compare reductions. Predicate non-overlap facts are
tracked through updates and rotation, not assumed from even/odd numbering.
A false guard normally causes no reads, faults or effects. Verification still
proves scheduling for all possible active guards; `.unc` compares are an exception
that write zero when false. Structural decode is never predicated away.

One bundle takes one cycle unless an explicit control transfer, nop, wait or
trap adds time. Taken direct/check branches cost three cycles including issue;
not-taken cost one. br.reg costs one if its current token is ready, otherwise
three; absent/mismatched token faults. Native call/return cost one when any ready
entry matches, else three. Counted/rotating branches always cost one. nop.n k
takes max(1,k) total cycles. No implicit timing repair is allowed. A load from a
same-bundle store does not forward; prohibited overlaps fault before effects.

## M5. Rotation and loop state

For logical n in a rotating bank, physical = base + ((n-base+RRB) mod size).
Banks are r32..63 (32), v16..31 (16), p8..15 (eight). Other registers never
rotate. Every source and destination, including qp, is mapped before the bundle
changes RRB. Branch registers, LC and EC do not rotate. Ordinary writes to RRB
are standalone quiet operations; loop.set is the user mechanism
to reset it. RRB=0 does not disable rotation; only br.ctop changes it during loops.

loop.set is standalone, unguarded and quiet. It reads unpoisoned ra, writes
LC=ra, EC=unsigned imm12 (0..4095), RRB=0, and *physical* p8=1,p9..15=0
at latency one. EC=0 is legal and means no epilogue. br.cloop tests snapshot LC;
if nonzero writes LC-1 at latency one and branches, else leaves LC unchanged
and falls through. It never rotates. Targets must be backward/self bundle starts.

br.ctop uses the same target restriction. If LC>0: decrement LC, rotate by
RRB=(RRB-1) mod64, inject new logical p8=1, branch. Else if EC>1: decrement EC,
rotate, inject new logical p8=0, branch. Otherwise fall through without rotation
or injection. A rotation is a logical shift of stage predicates: new p9..p15
read old p8..p14 under the new mapping; injection overwrites the physical
location formerly holding old p15. That location is an implicit destination.
Same-bundle writes to any stage predicate during br.ctop are illegal, and all
stage predicate writes must already be ready. Integer/vector writes may remain
in flight across rotation when physically disjoint and otherwise safe. At loop
exit the final mapping remains active; cleanup must use it or explicitly restore
RRB after saving live values. Interrupt save/restore retains it exactly.

The body executes before its first bottom test. N source iterations require a
zero-trip guard and LC=N-1. EC is the number of pipeline stages, not extra source
iterations. Nested loops save LC, EC, RRB and any live rotating data/predicates
before loop.set; restoring counters alone does not preserve rotating values.
No hidden hardware loop stack exists. Plain counted loops need save only the
active LC if EC/RRB are unchanged by their body/callees.

## M6. Target preparation and instruction delivery

Eight entries each hold one full target bundle (<=12 syllables), PC, image epoch,
generation, token and age. Accepted bprep writes bK at latency one and resets its
entry. The token names PC+epoch+generation, including while preparation is pending.
Preparation becomes ready exactly c+4 core cycles after issue, never earlier.
One request may be accepted each cycle using a second synchronous read path per
instruction bank, independently of normal fetch. Late response is a machine
implementation failure; no hidden fetch arbitration stall is legal. Overwrites,
bset, implicit b0 call writes, special-register branch writes and trusted repair
invalidate the affected token; stale responses cannot resurrect it. Multiple
ready entries matching a call/return destination select lowest K. Decisions use
pre-issue state. A handoff latch preserves selected data across same-bundle
invalidation. Direct br deliberately retains its three-cycle timing.

The instruction store must read every possible 48-byte bundle across bank and
64-byte boundaries in one scheduled fetch cycle; a single aligned 64-byte read
is insufficient by itself. A transfer/initial fetch has a defined pipeline
startup cycle in the profile. Normal consecutive bundles issue without a gap.
The reference uses 16 word-interleaved banks with two synchronous read paths.
Executable replacement clears preparation and loop buffers for the replaced
image epoch; no stale entry authorizes code or return addresses.

The loop buffer has 128 direct-mapped syllable entries: index=PC mod128,
tag=full PC and image epoch. Accepted lc.set, loop.set, br.cloop or br.ctop enables
fills, including that bundle. Subsequent accepted issues fill their syllables.
A taken loop branch sets the active interval [target,containing bundle end).
Within it a complete tag-matching bundle may replace primary instruction reads;
otherwise normal instruction SRAM serves it without extra cycles. Selected
next-bundle data is latched before fills can evict it. Contents persist across
nested loops/calls; the most recent taken loop branch sets the interval. Large
loops execute correctly with partial/no hits. Faults retain buffer state; reset
and executable replacement invalidate it. Preparation hits take precedence.
Counters count primary fetch requests, prep requests and complete loop hits,
including startup and retry primary fetches. These are logical requests, not
power estimates or counts of individual SRAM bank toggles.

## M7. Cycle boundary ordering

The normative ordering in [errata E-002](errata.md) governs simultaneous fixed
results, external events, deadlines, interrupts, wait publication and issue.
New external requests are eligible no earlier than the following core cycle.
