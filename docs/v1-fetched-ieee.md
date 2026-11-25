# Fetched V1 IEEE arithmetic RTL

The [IEEE profile](../profiles/rtl-v1-ieee-fetch.json) builds on the
[eight-slot core](v1-fetched-typed-vectors.md) with `V1_FP=1`.
Both F slots run binary64, binary32, bf16 and binary16 arithmetic, comparison,
lane selection and balanced reductions. The trusted host selects
`FetchProfile::IeeeFormats` to admit the broader verified subset.

The wide-format arithmetic pipeline retains the exact product significand.
Its alignment window leaves seven bits below the full-width product
significand and a bit above the leading position for carry. Terms close
enough for deep cancellation fit in the window together. For more widely
separated terms, the sticky bit preserves the side of a rounding midpoint.
The result stage rounds to nearest with ties to even, including gradual
underflow. A fused product and add round once. Each node of a reduction
rounds in the lane format. The four- and sixteen-lane trees retain the same
four-cycle result latency as the eight-lane tree.

The conversion unit handles vectors containing all six integer types and
all four floating formats. It preserves the corresponding lane numbers,
with zero fill when the destination has more lanes. Integer narrowing
wraps, float-to-integer truncates with saturation, and floating-point
destinations round to nearest with ties to even. The result writes back
after two cycles.

The bf16 dot unit adds two exact bf16 products and a binary32 accumulator per
lane. It aligns finite terms on a fixed quantum of 2⁻²⁶⁶ and combines them
before rounding. This retains a small accumulator even when two very large
products cancel. Signed zeros, NaNs, invalid products and opposite
infinities follow the [numerical contract](spec/numerics.md).

The profile supports all F opcodes except the exact-oracle reciprocal,
reciprocal square root and exponential approximations. The software
reference engines support those operations. The hardware verifier
projection continues to select the supported operations by profile.

## Validation

Full-capacity differential tests compare both software engines and RTL,
including issue timing, register and memory results and both F slots.
The IEEE tests cover all 100 source/destination lane type pairs, curated
arithmetic and reduction cases across the three newly added formats, and
large-cancellation and special-value bf16 dot vectors. A separate
16,960-case seeded test compares binary64 arithmetic to host IEEE
arithmetic and fused multiply-add.

```sh
make backend
cargo test --offline --test v1_fetched_ieee_rtl -- --nocapture
python3 scripts/synthesize_core.py --v1-ieee
```

Coarse synthesis counts 72 additional arithmetic lanes, two floating
conversion units and 16 bf16 dot lanes. The wide accumulator and many
register-file ports need device-specific mapping. The report measures
structural implementation and leaves physical resources, frequency,
power and board execution open.
