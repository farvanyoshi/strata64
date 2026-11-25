# Fetched V1 typed-vector RTL

The [typed-vector profile](../profiles/rtl-v1-typed-vector-fetch.json)
adds a second F slot to the [complete X profile](v1-fetched-x.md).
Enable all of its parameters, including `V1_F=1`. The trusted host uses
`ScalarFetchImage::from_verified_for(approval, FetchProfile::TypedVectors)`.

The core can issue two M, two I, two F, one X and one B operation in one
bundle. Reference limits still apply to extensions, dependencies,
writebacks and memory accesses. The two F slots share architectural
register files. Each has independent result paths at one, two, three
and four cycles. Earlier accepted F operations drain after a fault;
both F operations in the failing bundle are cancelled.

The profile covers the following additions:

- Signed and unsigned 8-, 16- and 32-bit vector lanes with wrapping
  addition, subtraction, multiplication and fused multiply-add. Lane
  operations include minimum, maximum, absolute value, comparisons,
  mask selection, shifts, and, or and xor.
- Integer broadcasts, extracts, reductions, integer-to-integer conversion,
  and both signedness modes of the four-product integer dot instruction.
  Conversion discards or fills lanes as defined by the V1 lane map.
- Binary32 comparisons, selection, absolute value, minimum and maximum,
  plus balanced sum and maximum reductions. Each sum node rounds
  separately. Minimum and maximum follow the V1 NaN and signed-zero
  rules. A scalar tail uses the existing binary32 multiply-add operation.
- Raw-byte permutation, equality mask and first-match search.

Float modes outside binary32, floating conversions, the bf16 dot product
and the approximation opcodes require a broader hardware profile.
The existing single-F profiles continue to select their own instruction
subsets and issue limits.

## Validation

The tests compare complete architectural state and cycle traces across
the full-size RTL and both software engines. One fixture fills all
eight issue positions in a twelve-syllable bundle and observes five
simultaneous vector writebacks. The verifier rejects a bundle sequence
that exceeds five.
Separate oracles cover every supported integer lane type, byte patterns,
dot signedness, conversion, binary32 cancellation, rounding, infinities,
NaNs, signed zero and false or cancelled writes. The compiled C and Rust
benchmarks cover dot product with a scalar tail and bounded matrix
multiplication with row and column canaries.

```sh
make backend
cargo test --offline --test v1_fetched_f_rtl -- --nocapture
python3 scripts/test_v1_workload_compiler.py
python3 scripts/synthesize_core.py --v1-typed-vectors
```

The coarse synthesis report counts two F slots, sixteen binary32
arithmetic lanes and two balanced reduction units. Instruction SRAM
keeps its two synchronous read ports per bank, and local memory retains
four banks with two synchronous compute reads each. FPGA mapping,
frequency, fit and board execution remain unmeasured.
