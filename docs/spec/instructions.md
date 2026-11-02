# Instruction formats and effects

The [catalog](../../isa/v1/isa.json) allocates all 163 opcode entries. Its `formats`
map assigns every operand field, legal L count and reserved bit; its instruction
records give reads, conditional writes, latency, initiation interval and feature.
A family entry is one opcode with explicitly enumerated type/mode combinations,
not permission to invent new suffixes. [opcodes.md](opcodes.md) is a generated
index. The complete semantic contract is the combination of those records and
the rules here, machine.md, memory.md, numerics.md and system.md.

## I1. Integer and predicates

All scalar arithmetic results are low64 unless high-half, count or comparison
is explicitly requested. Signed multiply-high uses the signed128 product's high
64 bits. Shifts mask by63; rot/roti rotate **right**; no shift-by64 undefined
case exists. min/max return the selected bit pattern; a tie returns a (the bits
are equal). popc/clz/ctz return counts0..64. extr start,width selects an in-range
contiguous field and zero extends. dep inserts rb into the old destination;
ra is unused and MUST encode zero. Both reject start+width>64 as an illegal
encoding. mov copies poison, movi clears it; neither transfers ACT identity.
sel consumes only the selected source; the unselected register may be poisoned,
but the verifier conservatively requires both possible sources ready. There is
no integer divide instruction; division/remainder are runtime sequences.

Comparison condition IDs are eq,ne,lt,le,gt,ge,ltu,leu,gtu,geu (mode-independent
opcode numbers in the catalog). Unsuffixed relations are signed64; u relations
unsigned64. The rd field directly names an even predicate p2..p14, with rd+1
implicit. This explicitly replaces the PDF's incomplete pair-index/mode packing.
An optional one-L descriptor has mode in bits[1:0]:

| Mode | Guard true, unpoisoned | Guard false | Poisoned input when active |
|---|---|---|---|
| normal (0, also no L) | pair=(cond,!cond) | no writes | pair=(0,0) |
| unc (1) | pair=(cond,!cond) | pair=(0,0) | pair=(0,0) |
| and (2) | pair=old pair AND (cond,!cond) | identity (no change) | force final pair=(0,0) |
| or (3) | pair=old pair OR (cond,!cond) | identity (no change) | force final pair=(0,0) |

Two compares in a bundle may target the same pair only when both use the same
reduction mode, AND or OR. Read the old pair once, combine all active
contributions component-wise, write once at latency one. Any active poisoned
compare forces the entire final pair to(0,0), including in OR mode; this explicit
poison exception overrides ordinary only-set behavior. No active contributions
means no change. Mixed reductions/normal writes to that pair are illegal even
under ordinary guards; complementary-guard normal writes remain the separate
mutually-exclusive-write exception. `.unc` false writes count in WAW analysis.
No reduction creates an implicit complement guarantee: OR may set both bits.
tbit's condition is `(ra >> unsigned rb)&1`; it has the same pair/mode rules.
pand/por/pnot address individual predicate bits and can write p1, but never p0.
All predicate reads/writes map through pre-issue RRB; destinations are physical.

## I2. Poison, implicit operands and fault suppression

Every data r/v has one poison bit, not a per-lane mask. Arithmetic, bit operations,
float, crypto, conversions, vector operations and reductions OR the poison of
all consumed data sources. A poisoned arithmetic result's **data bits are zero**
except mov/sel, which copy selected data and poison exactly. Arithmetic must not
raise numeric/parsing errors on poisoned operands; it returns poisoned zero.
A nonpoisoned numeric NaN is not poison. Predicate comparisons clear/reduce with
(0,0) on poison. Stores, DMA parameters, global request operands, special/branch/
loop register writes and memory addresses reject poison at issue. An ordinary
successful load, special-register read, async wait or mailbox receive clears
result poison. Speculative-load exceptions are defined in memory.md.

Writing any physical r/v invalidates that physical register's previous ACT
identity at issue, except ld.c when its matching record survives. A discarded
r0 result never installs an ACT record or poison. All formats implicitly read
their guard p[qp]. Table reads mentioning a condition or optional descriptor
apply only when that field exists. Reserved operands are not reads. An ordinary
unary typed operation has rb=0, c=aux=mode=flag=0 unless explicitly permitted.
Destructive accumulation reads old rd even when rd names a rotating register;
explicit accumulation instead reads descriptor c from the same data bank.
Whole-bundle checks precede changes to ACT, tokens, tags, counters or memory.
Fault cancellation cancels post-increments and implicit b0/LC/RRB writes too.

## I3. Local addressing and descriptors

`mem`/`vmem` without L use r[ra] as the byte address. rb=0 means no base
update; nonzero rb means signed6 post-increment scaled by access width (32 for
vld/vst,8 for d,4 for w,2 for h,1 for b). Thus vld [ra],+32 uses rb=1 without
an L, preserving the PDF loop density. Any L form requires rb=0. One L is
an addressing descriptor: signed16 increment in bits0..15, post flag16,
bits17..27 zero. If post=1, use old ra and then write ra+increment modulo2^64
at latency one, separately from load-data latency3. This permits the next
cycle's streaming load to use the updated base. The access range itself must be valid; the resulting
pointer may be one-past but may not be consumed for an invalid access. A zero
post increment still has a base destination. post=0 requires increment=0.
Two L words use that nonpost descriptor followed by signed28 byte offset;
address=unbounded unsigned ra + signed offset, with bounds check. There is no
combined post+offset form. These choices separate memory descriptors from
ordinary imm6+L immediates without changing existing zero-offset opcodes.

Signed loads are b/h/w; unsigned forms are b.u/h.u/w.u; d is raw64 (d.u is an
assembly alias). ld.ls defaults to ld.lsd; st.ls to st.lsd. Stores use low width
bits. Scalar alignment equals width; vld/vst require32-byte alignment. Address
and store data poison fault. Post-increment load with rd=ra is illegal, including
physical aliases after rotation, because it has two different writes. Vector
load/store base is an r and data is a v, so their indices do not alias.
Speculation operations are eight-byte only in v1 and prohibit post forms; offset
forms are allowed. Smaller/vector speculative loads must be expanded into
explicit recovery sequences rather than assigned undeclared encodings.

vgather reads eight unsigned32 byte offsets from v[rb]. Each address is base+
offset, aligned4. All eight lanes are checked before issue effects. The five-cycle
result uses the issue-time local snapshot, including SSB forwarding. Repeated
lanes are legal; any invalid lane faults the whole operation. A deterministic
multiport implementation must sustain one gather per M slot per cycle or report
a distinct initiation/reservation profile and reschedule it.

## I4. Typed F descriptors

Except vfma.f32's published no-L destructive form, typed operations require one
D descriptor. type[3:0] codes are f64=0,f32=1,bf16=2,i32=3,i16=4,i8=5,f16=6,
u32=7,u16=8,u8=9. Others illegal. aux[9:4], c[15:10], mode[19:16],
explicit-accumulator flag[20]; bits21..27 zero. Each operation's legal types are
enumerated in JSON. Additional constraints:

- fadd/fsub/fmul/fma read/write r; low type-width bits encode the value, upper
  bits zero on results. fma flag=1 selects scalar r[c], flag=0 requires c=0 and
  uses old rd. aux/mode zero. Other scalar binary operations require c/flag zero.
- vadd/vsub/vmul/vmin/vmax and vector logic/shifts read two v, write v; aux/c/
  mode/flag zero. vabs reads va, rb=0, other descriptor fields zero.
- vfma reads va,vb and old vd, or v[c] with flag=1; c<=31, aux/mode zero.
- vcmp writes scalar r[rd] lane mask, reads va,vb; mode0..9 denotes the condition
  list in I1 in that order; aux/c/flag zero. Floating u-comparisons are illegal.
  Floating eq/ne/lt/le/gt/ge use modes0..5; integer signedness comes from type,
  so integer modes6..9 explicitly force unsigned interpretation.
- vsel reads va/vb and scalar mask r[c], writes vd; aux/mode/flag zero. Each
  mask bit selects lane a when one, lane b when zero; upper mask bits ignored.
- vbcast reads scalar ra, writes vd; rb=0 and aux/c/mode/flag zero.
- vext reads va, writes scalar rd; rb=0, aux is lane index below256/typebits;
  c/mode/flag zero. Integer lanes zero-extend, including signed types.
- vred.add/vred.max read va, write scalar rd; rb=0, all non-type fields zero.
- vdotb.f32 type=f32; vdot8.i32 type=i32. Both use old vd or flag=1 v[c]. aux=0.
  vdotb mode=0; vdot8 mode0 signed×signed, mode1 unsigned va bytes×signed vb bytes.
- vrcp/vrsq/vexp2 are f32 vectors only; rb=0, all non-type fields zero.
- vcvt has its own single L: source type[3:0], destination type[7:4], other bits
  zero; rd/ra are v, rb=0. All catalog types may convert to all catalog types.
  Copying identical types is defined. Lane-count mismatch is specified in N3.

F latencies depend on operation and type as stated in JSON; no data-dependent
latency. There are no saturation, FP8, widening vector arithmetic or scalar
conversion encodings in v1. Scalar conversion uses vbcast+vcvt+vext or runtime.

## I5. Control and special operations

br label and br.reg bK are guarded; bprep is unguarded but may coissue with
compatible non-B operations. br.call always writes b0; the general PDF `bK`
link destination is restricted to b0 in v1. br.ret always reads b0. Both are
standalone unguarded quiet bundles. Preparation does not grant permission to
call, return or execute. bset can hold any64 value but transfer validates it.
chk.s tests poison only; chk.a also requires unpoisoned data and its exact ACT
identity. Checks preserve the checked value and the record. br.cloop/br.ctop,
loop.set/lc.set, halt, trap and eret are unguarded. nop.n may be guarded:
false consumes one cycle. halt requires all resources closed and stops only its
context. trap always raises synchronous cause Trap with no other issue effects.
eret is supervisor-only; its execution boundary is defined in system.md.

The JSON `latency` describes result visibility, **not total transfer duration**.
A branch with no register writes has latency0 and still consumes its issue cycle.
Wait's result is readable at its completion boundary, as defined in memory.md.
Read-only control snapshots are debugger observations, not an instruction that
can manufacture preparation readiness. B-register aliases through mov.sr/rs
share bget/bset timing and invalidation; direct aliases for LC share lc.get/set
semantics. More restrictive privilege/quiet rules of mov.rs still apply.
