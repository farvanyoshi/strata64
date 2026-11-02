# Numerical and accelerated operations

## N1. Representation and floating arithmetic

Lanes are consecutive little-endian bit fields, lane0 least significant. f64 is
binary64 (sign1/exponent11/fraction52,bias1023), f32 binary32 (1/8/23,bias127),
bf16 (1/8/7,bias127), f16 binary16 (1/5/10,bias15). A scalar float occupies the
low16/32/64 bits of r; upper bits of every narrow result are zero. Inputs ignore
upper bits. Integer lanes have the indicated8/16/32 width and two's-complement
or unsigned interpretation. Data bits are not implicitly converted by moves.

For each format, normal values are (-1)^s × (1+fraction/2^f) ×2^(e-bias);
subnormals use exponent1-bias without the hidden1. Exponent all ones is infinity
if fraction=0 and NaN otherwise. Both signaling and quiet input NaNs produce the
single positive quiet canonical NaN: f64 `7ff8000000000000`, f32 `7fc00000`,
bf16 `7fc0`, f16 `7e00`. No payload propagation or signaling exception exists.
There are no FP status flags, rounding-mode register or synchronous FP arithmetic
traps. Invalid operations produce canonical NaN; divide-by-zero in approximations
produces signed infinity where defined. Gradual underflow is mandatory; no FTZ/DAZ.

Arithmetic is ideal real arithmetic followed by one round-to-nearest,ties-to-even
to the destination format; overflow rounds to signed infinity according to RNE,
underflow rounds into subnormals/zero. fma/vfma compute exact a*b+acc with a
single final rounding. Infinity×zero and addition of opposite infinities are
invalid NaN, including such product in an FMA. NaN inputs canonicalize before
other special cases. Exact zero cancellation gives +0 under RNE; a sum of only negative-zero
additive terms gives -0. For FMA the product is one signed term; for dot the
two products and accumulator are three signed terms. Any nonzero-term exact
cancellation or mixed zero signs yields +0. Multiplication uses XOR of signs including zero; sub is add with b's
sign negated. Integer vector multiply/FMA compute exact products/sums then wrap
once to lane width, with no carry between lanes; their latency is three.

vmin/vmax floating implement minimumNumber/maximumNumber as follows: one NaN
returns the other numeric operand; two NaNs return canonical NaN. Between -0
and +0 min chooses -0, max chooses +0. Other ties return a's bits. vabs clears
the sign and canonicalizes a NaN. Signed integer abs(MIN) wraps back to MIN;
unsigned abs is identity. Float comparisons with any NaN give false except ne,
which is true. ±0 compare equal. No unordered condition encoding exists.

## N2. Vector arithmetic and reductions

Vector integer add/sub/mul/accumulation wrap at lane width; min/max signedness
comes from the type. Shift counts use the corresponding b lane masked by
(width-1). vshr is logical; vsra sign-extends for signed types and is logical
for unsigned types. Vector and/or/xor operate on all256 bits (the type descriptor
only partitions interpretation, not result). Poison of any consumed vector
poisons the entire result; no lane-wise poison exception is inferred.

vbcast repeats the low scalar lane bits. vsel selects lanes with mask bit i;
its result poison ORs both vector sources and scalar mask, even if the mask
happens to select only one vector. vcmp produces one bit per lane, upper bits
zero; poisoned input produces poisoned zero mask. vcmpeqb is the raw-byte alias
of the same equality-mask behavior. vperm returns byte va[index[i]] if the full
unsigned index byte<32, else zero; no modulo masking. vfindb scans from byte0,
returns32 if absent. vmatchlen returns the first differing byte index or32.

Reductions use an explicitly balanced adjacent-pair tree: combine lanes0+1,
2+3,...; next combine adjacent partials, until one remains. Float additions round
after **each node** in the input format. Integer addition wraps at each node
(the same final modular result); integer reduction results zero-extend lane bits.
Max reductions use the defined min/max NaN and signed-zero rules at every node.
All lengths are powers of two, so no ambiguous odd tail. Result scalar upper
bits zero. No reassociation is allowed without an explicit language optimization
request that accepts a different numerical result.

vdotb.f32 takes16 bf16 lanes in each source and eight f32 accumulator lanes.
For lane i compute the **exact** real expression
acc[i]+a[2i]*b[2i]+a[2i+1]*b[2i+1], then round once to f32. This is not two
successive f32 FMAs. If any term is invalid or infinite terms have opposite
signs, return canonical NaN for that lane. The general NaN and zero rules apply.
vdot8.i32 computes acc[i]+sum(j=0..3,a[4i+j]*b[4i+j]), wraps modulo2^32.
`.su` means va unsigned8, vb signed8; default both signed8. No saturation.

## N3. Conversions

vcvt maps corresponding lanes i=0..min(source lanes,destination lanes)-1.
Extra destination lanes are zero, extra source lanes ignored. This defines
narrow/wide storage without an implicit two-register result. Float→float is RNE
with gradual underflow, canonical NaN and preserved zero sign. Integer→float
uses source signedness then RNE. Float→integer truncates toward zero and
**saturates** to the destination type's range; NaN gives zero, infinities give
the appropriate endpoint. Integer→integer reduces modulo2^destination_width
(extend with sign for a signed source before reduction, zero for unsigned).
Same-type float conversion canonicalizes NaNs; integer same-type is identity.
Poison propagates to the whole destination and yields zero data bits. Conversion
semantics do not depend on the C/Rust language's rules for out-of-range casts;
the compiler must lower any different language semantics explicitly.

## N4. Approximation oracle

vrcp(x)=1/x, vrsq(x)=1/sqrt(x), vexp2(x)=2^x, independently per f32 lane.
These opcodes have one **bit-exact** oracle, rather than implementation-selected
results within an error envelope:

1. Evaluate the stated function as an exact real and round RNE to binary32 y.
2. If y is finite normal, round its significand RNE to13 significant bits
   (one hidden plus12 fraction), setting the low11 fraction bits zero. Carry
   into exponent is allowed. If that rounding would overflow to infinity,
   retain y instead.
3. If y is subnormal, zero, infinite or NaN, retain y, with NaN canonicalization.

For a finite nonzero real result whose correctly rounded result is normal and
finite, this stays within relative error2^-12; subnormal absolute rounding error
is at most half the least subnormal step, without a relative promise. Infinite
range overflow is not a bounded relative approximation. This deliberately
strengthens the PDF's unspecified approximation into a reproducible result.
There is no claim that one refinement FMA yields full precision for every input.

Special cases: reciprocal(±0)=±infinity; reciprocal(±infinity)=±0.
rsqrt(+0)=+infinity, rsqrt(-0)=-infinity, rsqrt(+infinity)=+0;
negative finite or -infinity gives NaN. exp2(-infinity)=+0,
exp2(+infinity)=+infinity, exp2(±0)=1. All NaNs canonicalize. Exact exp2 is a
mathematical specification; hardware must implement the same final bits (for
example a proven table/polynomial), not an unconstrained host libm call.

## X1. Bits, CRC and varints

Carryless product = XOR over set bits i,j of ra/rb of 1<<(i+j), a128-bit
polynomial with bit0 coefficient x^0. clmul returns low64, clmulh high64.
pext scans mask bit positions low→high and packs source bits; pdep reverses that
mapping, zeroing unselected bits. Empty masks yield zero. HMIX uses the exact
unsigned128 product in the catalog and XORs halves; it is not a cryptographic hash.

crc32c starts c=low32(ra), ignores high32, processes eight rb bytes from least
significant to most. For each byte c XOR=byte; repeat8 times:
c=(c>>1) XOR (0x82f63b78 if c&1 else0). Return zero-extended32 c.
No initial/final complement or byte reversal is implicit.

Varint input bytes0..7 are ra low→high, bytes8..15 rb low→high. Starting at byte0,
find the first byte with bit7 clear in bytes0..9; output is the sum of low7 bits
shifted7*i. At byte9 only low bit0 may be set; any other payload bits or bit7
means overflow/malformed. No terminator by byte9 means malformed even if bytes
10..15 contain one. Redundant zero groups are accepted; no canonical-minimality
check. varint.d faults on malformed, varint.len returns0. For poisoned inputs
both instead produce poisoned zero, without parsing error. varint.e handles
values<2^56, emits minimal LEB128 bytes low→high with continuation set except
last, unused output bytes zero. Zero emits one zero byte. Other values fault;
varint.elen returns0 for them. Byte decoding never reads memory by itself.

## X2. AES and SHA-256 mapping

Algorithms are pinned to [NIST FIPS197-upd1 (2023)](https://doi.org/10.6028/NIST.FIPS.197-upd1)
and [FIPS180-4 (2015)](https://doi.org/10.6028/NIST.FIPS.180-4), irrespective of
future revisions. These references specify the S-box and round functions, not
STRATA register packing. There is no implicit key schedule, padding, input
byte swap, block chaining or final digest addition.

Each AES half independently maps bytes4*c+r to state[row r,column c]. va is
state; vb supplies equally packed round key. aesenc = SubBytes, ShiftRows,
MixColumns, XOR key in that order. aesenclast omits MixColumns. aesdec =
InvShiftRows, InvSubBytes, InvMixColumns, XOR key in that order (key must be
transformed appropriately by software for the inverse cipher).
aesdeclast omits InvMixColumns. Output retains the same byte mapping. All input
poison bits OR into the result; no operation handles a full AES message.

SHA lane0..7 are unsigned32 a,b,c,d,e,f,g,h. sha256r vd+=va reads old destination
state and source lanes0,1 as already-added (K_t+W_t) modulo2^32; source lanes2..7
are ignored. Perform two ordinary SHA-256 compression rounds in order; no
feed-forward. Each round:
T1=h+Sigma1(e)+Ch(e,f,g)+kw, T2=Sigma0(a)+Maj(a,b,c),
(a,b,c,d,e,f,g,h)=(T1+T2,a,b,c,d+T1,e,f,g), all modulo2^32.
Sigma0=ROTR2 XOR ROTR13 XOR ROTR22, Sigma1=ROTR6 XOR ROTR11 XOR ROTR25;
Ch=(e&f) XOR (~e&g), Maj=(a&b) XOR (a&c) XOR (b&c).

sha256msg interprets va lanes as W[t..t+7] and vb as W[t+8..t+15]. Generate
W[t+16..t+23] sequentially using W[j]=sigma1(W[j-2])+W[j-7]+
sigma0(W[j-15])+W[j-16], modulo2^32. sigma0=ROTR7 XOR ROTR18 XOR SHR3;
sigma1=ROTR17 XOR ROTR19 XOR SHR10. Write those eight new words in order.
SHA standard big-endian message-byte assembly is the caller's responsibility;
the instruction operates on numerical32-bit words. Poison is per whole vector.
