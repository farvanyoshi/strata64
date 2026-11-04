# ABI, privilege, verification and loading

## S1. Special registers and control access

mov.sr rd=SR[ra] reads at latency1, producing ordinary unpoisoned scalar data.
mov.rs SR[rd]=ra rejects poison, is standalone/unguarded and quiet, and validates
the complete new value before effects. Every writable branch alias invalidates
its preparation entry; LC writes enable counted-buffer fill. Unlisted IDs are
illegal. Read-only writes fault Privilege; reserved bits set fault Illegal.

| ID | Name | Access | Definition |
|---|---|---|---|
| 0 | CYCLE | user read | issue-cycle snapshot of core cycle |
| 1 | MODE | user read, supervisor write | bit0 T (0 F), bit1 fixed-interleave (0 switch-on-wait), bit2 interrupt enable, rest zero |
| 2 | LC | user R/W | full64; same value effect as lc.get/set |
| 3 | EC | user R/W | full64; loop.set immediate is a narrower convenient form |
| 4 | RRB | user R/W | low6, other bits zero; quiet mapping change |
| 5 | ISSUE | user read | this context's accepted-issue counter |
| 6 | COREID | user read | physical core index |
| 7 | THREADID | user read | physical context index0..3 |
| 8..15 | b0..b7 | user R/W | aliases of branch state |
| 16 | TVEC | supervisor R/W | verified handler bundle start; zero reset disables dispatch |
| 17 | EPC | supervisor R/W | suspended fault/restart syllable PC |
| 18 | CAUSE | supervisor read | codes in T1 |
| 19 | BADADDR | supervisor read | failing address or zero when not applicable |
| 20 | FAULTCYCLE | supervisor read | detection cycle |
| 21 | READYCYCLE | supervisor read | after fixed drain and before handler fetch |
| 22 | TSTATUS | supervisor R/W | bit0 retry permitted, bit1 skip/repaired path authorized; rest zero |
| 23 | PRIV | user read, supervisor write | 0 user,1 supervisor; user entry is validated next PC |
| 24..27 | WAIT_ASYNC/DMA/MBOX/FENCE | supervisor R/W | W>=1, applied only to newly started waits |
| 28 | IRQMASK | supervisor R/W | low16 enabled interrupt sources |
| 29 | IRQPENDING | supervisor read/write-one-clear | low16 pending level/edge snapshot |
| 30 | PROFILE_ID | user read | first8 SHA-256 profile digest bytes as little-endian u64; compatibility hint only |
| 31 | IMAGE_EPOCH | supervisor read | nonreused executable identity generation |
| 32 | CTXSEL | supervisor R/W | saved-state repair selector, see below |
| 33 | CTXDATA | supervisor R/W | selected suspended r/v chunk/predicate/b/counter |
| 34 | CTXPOISON | supervisor R/W | selected saved r/v poison0/1 |
| 35 | WAIT_STATUS | supervisor read | bit0 suspended wait; bit1 expired; bits2..3 class0async/1dma/2mbox/3fence; rest zero |
| 36 | WAIT_START | supervisor read | saved start cycle, zero if no suspended wait |
| 37 | WAIT_DEADLINE | supervisor read | saved deadline in T, zero in F/no wait |
| 38 | ERROR_TAG | supervisor read | bit0 valid, bit1 DMA, tag[5:2], generation low58[63:6] |
| 39 | ERROR_PROGRESS | supervisor read | confirmed completed bytes/blocks for external error; unit in tag kind |
| 40..42 | FETCH_PRIMARY/PREP/LOOP_HIT | supervisor read | core request counters modulo2^64 |

MODE changes require **core-wide quiescence**: no pending fixed writes, no live
tags/leases, no epoch/commit and no suspended wait in any context. Fixed interleave
and switch-on-wait may be combined with either F or T wait semantics; F+switch
and T+fixed are the defaults for their usual purposes, not conflated bit meanings.
Changing PRIV to user permits only a verified user region and closes supervisor
access from the next bundle. No user memory-protection/MMU guarantee is implied.
Supervisor control must not create a scheduling-invalid resume state.

CTXSEL low6=index, bits7:6=bank (0 r,1 v,2 p,3 control), bits9:8=vector64-bit
chunk0..3; other bits zero. r indices0..63, v0..31,p0..15; nonvector chunk must0.
Control index0..7 selects b0..7,8 LC,9 EC,10 RRB. Other indices illegal. Window
exists only in an active trap after drain. r0/p0 writes are discarded. Writes
target saved **physical** registers and invalidate saved ACT identities; writes
to saved b invalidate tokens; RRB values must<=63, predicate/poison writes<=1.
Writing CTXDATA to r/v clears poison; CTXPOISON can subsequently mark data poison
explicitly. User cannot manufacture preparation readiness through this window.
ACT/SSB/tags/cache/buffers remain retained state, not writable through CTXDATA.
A complete checkpoint uses the trusted host interface's typed state format;
unsupported repair is a stop-and-restart operation after resolving live writes.
IRQMASK/PENDING/TVEC trap setup is supervisor only. Pending level interrupts
reassert if the external source stays high after acknowledge.

## T1. Precise faults, traps and interrupts

Cause values1 Data,2 Fetch,3 Poison,4 Varint,5 Deadline,6 Illegal preserve the
prototype numbers. Add7 Resource,8 Privilege,9 External,10 Trap,11 DoubleFault,
12..27 IRQ0..15. BADADDR is the unsigned offending address; on structural fault
it is the offending syllable PC; if more than one subaccess fails, choose lowest
lane/byte/descriptor index. Multiple active operations faulting in one bundle
select first M,I,F,X,B syllable order. A structural decode fault takes priority
before operand evaluation. Inactive operations do not contribute faults except
specified unc writes. Pure integer/float arithmetic never traps on overflow.

A synchronous local fault cancels the whole issue bundle before any effects.
Earlier issued fixed results drain, including any earlier scommit publication;
no new user bundle issues. Preserve user state, resources and exact failed PC.
Handler readiness is bounded by max fixed remaining latency, <=16 core cycles
in the reference; handler first instruction follows one fetch cycle. This is a
bound after recognition, not after an arbitrarily disabled interrupt request.
Only uninterruptible commit may delay recognition until its publication. Tags/
DMA continue externally; draining does not wait for them and cannot erase them.
A handler is admitted with no pending user register/commit writes, but retained
open epochs/tags remain **suspended**, unlike the stronger call quiet point.

Hardware switches to a separate supervisor trap register bank (same r/v/p/b/LC/
EC/RRB sizes, initially r/v/b/counters=0, p0=1, except r7=trap-stack top
and r4=trap-stack floor) so the handler cannot accidentally
clobber the suspended user context. It uses a profile-declared per-context trap
stack in local store, disjoint from user arenas/stacks/cache/DMA leases. Handler
may use local ordinary memory, arithmetic and verified control, special repair,
tag.cancel, trap halt/eret; it may not issue async/DMA/cache/speculation/loop
commands or another trap. Interrupts are masked during the handler. Handler control uses direct branches and unprepared native calls/returns only;
bprep/br.reg are prohibited. The suspended user preparation entries continue
aging but are not consulted or invalidated by the trap branch bank; user loop
buffer fills are frozen during handler issues. A second
handler fault records DoubleFault and stops the context; no hidden nesting stack.
A disabled TVEC stops for trusted host service, retaining identical saved state.
Neither physical host servicing time nor bank-copy time is silently invented:
instruction-level handlers run in modeled cycles; frozen host service does not.

EPC defaults to failed bundle. TSTATUS.retry=1 only for retryable faults with no
irreversible failed-bundle effects. Supervisor may repair values/memory and retry,
or set a different independently verified quiet restart PC plus authorized
skip bit. eret is standalone, no handler writes pending, validates EPC and user
state against its verified resume contract, then restores the bank and issues
there after one fetch cycle. It does not reset tags, generation, RRB or buffers.
If the original wait is resumed at its saved PC, its original deadline persists;
changing to a repaired path abandons the wait instruction, not its tag. Trap
handlers have a verified per-entry resume-state descriptor; arbitrary PC changes
that cannot satisfy it are rejected. There is no unverified return-to-any-address.

Interrupts are sampled between bundles, with lowest enabled IRQ number first.
They save the next not-yet-issued PC. During a wait they save the wait PC/start/
deadline. A nop or branch bubble can be interrupted at a cycle boundary, saving
the remaining explicit delay; returning finishes that delay before the next
bundle, avoiding early issue. No interrupt is inserted inside commit. The16-cycle
drain bound plus one fetch is the reference dispatch bound **after eligibility**;
IRQ latency while masked has no bound. External uncorrectable errors may be
terminal machine checks rather than precise rollback. Host/local repair must
invalidate overlapping ACT/cache state and respect outstanding leases.

## H1. Four contexts

Fixed interleave reserves core cycles c mod4=k for context k, even if k is blocked,
halted or disabled: unused opportunities are idle, never stolen. Per-context
issue distance for a latency L result is ceil(L/4) opportunities, provided the
same phase and no intervening control delay. A nop/wait/branch delay is measured
in core cycles, then next issue occurs at the first eligible opportunity. Thus
a three-cycle fallback may fit before the next opportunity and need not add a
whole extra opportunity; the compiler/verifier uses this rule explicitly.
Preparation ages, pipelines, DMA and commit advance each core cycle, not each
thread issue. Full-profile resource calendars include cross-context writebacks
and shared service reservations; checking four programs in isolation is not enough.

Switch-on-wait retains an owner until a wait cannot finish in its issue cycle,
it halts/traps, or it explicitly enters supervisor scheduling. A blocking wait
marks owner blocked and picks next ready context in round-robin order from owner+1;
switch cost zero bubbles, next owner may issue next cycle. Once response enables
wait completion, the context becomes ready but does not preempt current owner;
its wait publishes through the dedicated completion path, and its next turn
issues the following bundle. While interrupted, the saved wait completes only
through the defined resume path. Core-time T
deadline/completion continues even when unscheduled; the next actual instruction
may wait for ownership. Deployments needing exact per-thread issue schedules use
fixed interleave. Wake/interrupt tie order is context index.
No fairness promise exists for a context that never waits/yields; a supervisor
interrupt can enforce time sharing. The machine has no hidden time-slice policy.

Two cores share global memory/fabric/mailboxes, not register/local state. Remote
local transfers and cache ownership are explicit. Concurrency results require
synchronization; context isolation, timing noninterference and side-channel
resistance are separate properties requiring deployment evidence. Reading CYCLE,
branching on secrets, cache hit paths or varying loop counts can reveal secrets
in T. A constant-time claim requires a verified secret-independent trace and
public bounds, not merely MODE.T=1.

## A1. Bare-metal ABI v1

Code uses little-endian data, syllable PCs,64-bit pointers, 8-bit char,16-bit
short,32-bit int,64-bit long/long long, IEEE f32 float and f64 double. Plain char
is signed. `_Bool` is byte0/1 in memory, normalized0/1 in scalar registers.
Object alignment is natural capped at32 (vectors32); aggregate layout follows
declaration order with padding to each field alignment and total multiple of
maximum field alignment. No bitfield/long-double ABI, exceptions, variadics or
hosted library ABI is standardized by this bare-metal release; frontend use of
those requires rejection or a separate named ABI.

r0 constant. r1 local globals base, r2 global-region base, r3 thread/runtime
pointer, r4 stack floor, r5 arena limit: callee-preserved. r6 caller scratch or
hidden aggregate result pointer. r7 downward stack pointer, callee-preserved on
return, always32-byte aligned at calls. r8..r15 are eight scalar arguments in
source order; further scalar arguments occupy8-byte incoming stack slots above
the callee frame, in source order. Narrow integer args/results are sign/zero
extended according to type; narrow float upper bits zero. Result in r8, second
64-bit result r9 only for an explicitly declared two-word ABI type. Void has no
result. Vectors and aggregates pass by pointer to caller-owned aligned copies;
aggregate/vector result uses caller-provided storage addressed by r6. No implicit
aggregate register decomposition. Functions must agree on their signature metadata.

r8..r63, all v, all writable p, b1..b7, LC,EC,RRB are caller-clobbered. b0 holds
return PC and must be saved before nested calls and restored before return.
Every native call/return boundary has RRB=0 and closed resources: no fixed writes,
live async/DMA tag, SSB epoch/commit or active cache fill/flush. ACT records may
remain but have ordinary invalidation rules. A caller preserves live rotating
values and their predicates in memory before resetting RRB; restoration reloads
them under the restored mapping. Counted-only caller saves LC around calls/child
loops when needed. Full pipelined/nested loops may need LC/EC/RRB plus live banks.
No callee-saved rotating bank or protected shadow call stack is implied.

At each frame offset0 is caller SP, offset8 saved b0, following slots hold spills,
loop preservation, objects and outgoing stack args; frame size rounded32.
SP subtraction/addition and floor/arena checks occur before touching frame bytes;
no wraparound. There is no red zone. Callers retain ownership of borrowed objects
until return. Bootstrap initializes globals, arenas and each stack once, sets
r1..r5/r7 and invokes entry, halting at its native continuation. Recursion enters
the function body without reinitialization. Default user stacks must exclude
cache/data arenas, each other and reserved trap stacks. Trap stacks are4 KiB per
context at the top16 KiB of reference local store; different profiles declare
explicit ranges. User memory safety is checked by compiler/runtime, not granted
by general-purpose register timing verification.

C and Rust no_std share this ABI through one backend; Rust layout that is not
`repr(C)` remains language/compiler-specific and cannot cross C boundaries by
value. Continuation-dispatch and native-call ABIs of prototype0.12 remain legacy
namespaces; enabling v1 does not silently change old compiler command defaults.

## V1. Independent verifier and guarantees

Verification operates on final relocated bytes, not a compiler schedule graph.
Decode every executable region including unreachable operations, bound bundle
lengths and check supported encodings/types/fields. Derive bundle starts, direct
edges, native call destinations and continuations, preparations and finite
branch-register provenance. A continuation must exist immediately after a native
call. Persisted target sets MUST equal independently derived sets, not be supersets.
A br.reg requires proven literal/preparation provenance on every incoming path;
unknown arbitrary indirect targets are rejected. Analyze every possible target.
Each return joins **all** legal continuations, supporting recursion without
unbounded verifier call stacks. Runtime checks return membership and current
image epoch before effects. Substitution of another legal continuation is not
protected call nesting and remains outside the guarantee.

Track physical-register readiness/poison provenance, pending writebacks, predicate
exclusion/reduction facts, branch preparations and minimum ages, LC/EC/RRB finite
mapping sets, ACT possible identities, SSB epochs/counts, tags/generations, DMA
range leases, cache set reservations and control/resource lifetimes. Loop analysis
uses a fixed point and may reject code whose bounds or rotation are unprovable.
At joins, retain all possible mappings/targets, maximum pending distances and
occupancies; incompatible tag/lease/epoch states need a verified merge/cleanup,
not guessed equality. Use fastest possible taken cost (one) when uncertain
preparation might succeed. Bubbles cannot be assumed to fix an unsafe schedule.
Reference cross-context shared resource calendars are checked as a deployment
unit, including future writeback collisions. Capacity failures diagnose the
bundle, resource, path and required wait/proof. Nontermination is not a verifier
error; analysis resource exhaustion is conservative rejection, never acceptance.

Call destinations, continuations, arbitrary prepared indirect entries and handler
entries require their specified quiet incoming state, even via an ordinary
branch. A br.ctop loop entry can carry the proved rotating pipeline state through
its direct back-edge; it is not an unrestricted indirect entry. Proof annotations
have explicit types/ranges/byte locations and are validated. No annotation can
relax decode, add executable targets or fabricate free tags/preparation ages.

Speculation-region annotations identify load/check/bounds dependencies. Verifier
must reject fill/write/send before the controlling check, and dependent hoists
across an unproved bounds guard. If full dependency/security proof is unavailable,
reject the speculative transformation or use nonspeculative code. This proves
the stated scheduling/resource and speculation discipline, not general memory
safety, source correctness, secrecy, authentication, immunity to every Spectre-
like software gadget or hardware side channel. Those require separate evidence.
A VerifiedProgram binds exact code, profile, ABI, control sets, proofs and image
epoch. Word-based APIs must construct the same validated object, not bypass it.

## E1. Executables, staging and dynamic code

The full v1 ELF64 container uses experimental e_machine0xff64 and architecture
marker **STRATA04**, never STRATA01/02/03. Existing prototype files retain their
old decoder/profile hashes and are not reinterpreted as v1. This namespace split
is intentional: broader rotations, numerics and ordering are not binary-compatible
with all old scalar assumptions. Objects carry the same architecture identity;
linking mixed identities is an error. Files are ET_EXEC with ELFCLASS64,
ELFDATA2LSB,OSABI0,ABI-version0,e_flags0. ELF code addresses are
0x8000000000000000 + 4*syllable_PC; local-data segment addresses are LS byte
offsets. e_entry uses the code address mapping. Only nonoverlap within the same
address space is permitted; code/data map to different ELF virtual windows.
Other virtual windows and load flags beyond R/W/X are rejected. Code-pointer
ABS relocations explicitly remove that ELF window and divide by4; ordinary data
pointers remain byte addresses. ELF addresses/sizes are bytes; conversion
to syllables checks divisibility by4. Linker relocations are Branch18=1,Check12=2,
Call18=3,Prep40=4 (unchanged site rules) and ABS64=5 for data64, ABS32=6 for
bounded data32. Code relocation sites must match the exact expected opcode,
extension count and zero placeholder; no relocation into L alone or mixed sites.
Absolute code addresses are syllable units only under a typed code-pointer symbol;
untyped address arithmetic cannot manufacture an executable permission.

STRATA04's one PT_NOTE is little endian, name `STRATA64\0` (namesz9 padded to12),
type1. Descriptor starts magic8 `STRATA04`, u32 major1,u32 minor0, followed by
SHA-256(isa.json exact bytes, including normative-document hashes), SHA-256(profile exact bytes), SHA-256(manifest bytes),
all32-byte digests. Remaining descriptor bytes are the canonical UTF-8 JSON
manifest (no BOM, sorted keys, separators comma/colon, no whitespace, integer
numbers only). File maximum16 MiB reference; manifest maximum1 MiB. Code/data
segments are4096-aligned file offsets, p_memsz>=p_filesz, nonoverlapping,
W and X mutually exclusive; unfilled data bytes zero. Padding is zero. User entry
must be a verified bundle start. Images larger than IS require overlays described
in the manifest, never demand instruction paging.

Manifest required keys: architecture, abi, profile_digest (lowercase hex), entry
(syllable integer), regions (array of {id,kind,base,bytes,sha256,privilege}; kind
code/data; code base in syllables, data base local bytes), calls, returns,
preparations, indirect_targets (sorted unique syllable arrays), handlers (array
of {pc,resume_contract_digest}), proofs_digest, deployment_digest, return_bitmap_digest, overlays
(array of {region_id,global_source,byte_count,sha256,entry_targets}). Empty arrays
are explicit. Extra keys/version combinations rejected. Digests bind exact region
bytes after relocation, proofs and deployment resource/range contracts. SHA-256
is a binding identity, **not a signature**. An untrusted host is not authenticated.
The catalog binds the exact normative README,machine,instructions,numerics,
memory,system and implementation-errata document bytes through its normative_document_sha256 map.
Changing their semantics without updating the catalog is a consistency failure;
the resulting changed catalog hash invalidates scheduled artifacts.
The return_bitmap_digest hashes the complete little-endian u32-word bitmap
(including zero entries) derived from returns and the bound IS capacity.
Canonical note/hash validation and independent verification are both mandatory.

`ifetch` is supervisor-only, uses a DMA tag and stages bytes into an inactive,
nonexecutable instruction region. It captures rd as an instruction-store **byte
offset**, ra as the global source byte address, and rb as the byte count;
destination/length are divisible by4. It rejects
any overlap with executing code, pending fetch/preparation or suspended retry/
return regions. dma.wait completes staging only; **it never sets executable bits**.
Trusted installation service then verifies final bytes/control metadata/profile/
proofs and grants executable ownership atomically while all affected contexts are
stopped at closed-resource quiet points. This service is an external privileged
protocol, not a variable-latency user instruction. Commit of a new executable epoch
updates all permission maps together, invalidates affected buffers and rejects
stale VerifiedPrograms. Old continuations on any live stack must remain executable
or replacement is rejected; no guessing that a stopped stack is empty. Removal
uses the same quiescence checks. Dynamic/JIT code takes this identical path.

Return bitmap has one bit per IS syllable (4 KiB at32768 words); only independently
derived continuations are one. Host loads **all** words including zeros before
execution. Range check precedes asynchronous bitmap lookup. Prepared/indirect
permissions are separate, never ORed into return permission. Loader manifest
binds code, complete bitmap, other control metadata and profile. Code/permission
writes are blocked while running or faulted outside the atomic installation
protocol. Supervisor state repair cannot replace code under a suspended PC.
Hardware may rely on a trusted verified loader but must enforce write boundaries
and runtime target membership. It does not have to implement the verifier in RTL.

## C1. Compiler and portable artifact contract

STRATA-IR is versioned SSA with explicit types, dependencies, alias facts, checked
bounds, profile provenance, speculation opportunities and source locations. Its
artifact contains architecture/ABI version, producer toolchain version, input
module hashes and canonical profile-data digest. Missing/mismatched optimization
profiles prohibit profile-dependent speculation/residency choices, not correct
conservative execution. Instrumented conservative programs bootstrap profiles.
Install-time work repeats scheduling, physical/rotating allocation, bundle emission
and independent verification for the selected exact machine profile. Cache keys
bind IR+profiles+backend version+machine description+architecture. Changed latencies,
reservations, capacity, context policy or architecture invalidate scheduled caches.
No portable serialized compiler-IR byte format is imposed by the hardware ISA;
the eventual toolchain must publish its own schema before claiming IR interchange.

Memory planning tiers remain A fixed objects, B affine tiled/double-buffered
streams, C profile-resident objects, D unknown/reused via default software cache,
E proved/profiled nonreused bypass. Unknown accesses fall to D, with safe miss paths
for all inputs, including unlike profiles. Compiler optimizations may change
performance but not source-observable results/recovery. A subset compiler may
lower unsupported operations to correct software sequences or reject them;
it cannot emit full-profile instructions into a scalar-profile image.

## E2. Proof and deployment payloads

STRATA04 carries `.strata.proofs` and `.strata.deployment` nonallocated
SHT_PROGBITS sections, each the canonical JSON encoding above, at most1 MiB.
Their exact bytes match the manifest digests; absence is illegal even for empty
proofs. Proof payload is an array of records, with no extra keys:

- `{kind:"range",pc,register,min,max,stride}`: unsigned scalar interval and
  congruence at bundle entry; stride>=1. Verifier must derive an equal or tighter
  fact from code/entry constraints on every path, not accept the asserted range.
- `{kind:"disjoint",pc,left_slot,right_slot}`: numbered operations' local byte
  footprints at that bundle do not conflict for all reachable active guards.
- `{kind:"loop_bound",header,latch,max_backedges}`: an unsigned finite backedge
  bound derived from decoded updates/control; not a termination guarantee for
  arbitrary unrecognized source code.
- `{kind:"speculation",load_pc,check_pc,bounds_pc}`: a required dependency/check
  relation to validate against decoded CFG/dataflow; it grants no permission by
  itself. Every hoisted chain must have a dominating validated bounds fact or a
  recovery path before any observable side effect, per V1.

All pc values are bundle starts; registers0..63; intervals min<=max<=2^64-1.
All other numbers are nonnegative integers within code/profile capacities.
Empty array is permitted for code needing no annotations. Unrecognized proof
kinds are rejected. The verifier may reject difficult proofs; no solver time-out
turns an assertion into authority. Ordinary machine bounds/faults remain in force.

Deployment is an object with keys `mode`, `wait_budgets`, `contexts`, `ranges`.
mode is the MODE bit pattern; wait_budgets is the four-element async/DMA/mailbox/
fence W array. contexts contains `{core,thread,entry}` for every enabled context,
sorted by core then thread. ranges contains `{core,thread,base,bytes,kind}`;
kind is `stack`, `arena`, `globals`, `cache`, `trap` or `owned`, in that order for
a context. Zero-length ranges allowed except stack/trap. Base/bytes are local
bytes; overflow/out-of-profile bounds and unauthorized overlap rejected. Ordinary
ranges are exclusive; a deliberately shared object must use the single `owned`
range with an explicit verified ownership handoff rather than duplicating a
range in two contexts. Trap ranges have the exact profile sizes/locations.
Unallocated bytes cannot be claimed by an optimization as implicitly resident.
The loader verifies entries,initial register bounds/ABI setup and whole-core
resource compatibility with this declared deployment. Dynamic supervisor changes
must revalidate the affected deployment before allowing user execution.

## T2. Resume contract representation

Handler resume contracts are independently derived abstract entry states as
defined in [errata E-003](errata.md). Persisted digests never grant new facts;
repair and EPC changes must satisfy the derived contract before user execution.

## E3. Canonical string bytes

[Erratum E-004](errata.md) defines Unicode,escaping and integer canonicalization
for all hashed JSON wire payloads. No duplicate object keys are accepted.

## E4. Deployment range ordering

[Erratum E-005](errata.md) fixes range ordering and per-context trap-stack
placement. Parsing deployment/proof records establishes their shape only;
verification must independently establish every asserted program fact.

## E5. Initial container attributes

[Erratum E-006](errata.md) fixes ABI/region representations, ELF structural
attributes and initial section support. Container inspection validates integrity
and structure; only full deployment/proof/resource verification grants execution.
