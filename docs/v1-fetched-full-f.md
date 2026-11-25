# Complete fetched V1 F-class RTL

The [full F profile](../profiles/rtl-v1-full-f-fetch.json) enables all V1
F and X instructions for one context in Mode F. It builds on the
[IEEE arithmetic profile](v1-fetched-ieee.md) with `V1_APPROX=1`.
The trusted host selects `FetchProfile::CompleteF` for verified images.

Each F slot accepts a binary32 reciprocal, reciprocal square root or
exponential every cycle. Eight lanes compute in parallel, and the result
writes back six cycles after issue. A dedicated six-cycle writeback path
can publish beside shorter F operations and M or X results. The verifier
checks the aggregate reference limits. Whole-bundle cancellation and
drain apply to these results.

## Reciprocal and reciprocal square root

Decode a finite nonzero operand as `s × 2^q` and determine the exact
result exponent from the leading bit and whether `s` is a power of
two. At the selected binary32 quantum `2^p`, reciprocal compares
candidate integer `m × s` with `2^(-q-p)`. Reciprocal square root
compares `m² × s` with `2^(-q-2p)`. This comparison over nonnegative
integers gives the unrounded significand.

Four pipeline stages select six candidate bits each. The square
recurrence keeps `m × s` and `m² × s`, so it can test the next bit
with shifts and adds. The final stage compares the exact midpoint to
decide nearest-even rounding. It applies the defined subnormal quantum
where needed. A second rounding reduces a normal result to thirteen
significant bits, retaining the first result if this second rounding
would overflow. The special cases follow the architecture's NaN,
infinity and signed-zero rules.

## Exponential enclosure

For nontrivial inputs, split the exact binary32 argument as
`n + j/256 + r`, where `n` is its floor and `0 ≤ r < 1/256`.
The fractional decomposition is exact in Q2.62 because the binary32
inputs with magnitude at most 2⁻²⁶ take the exact-rounding shortcut to
one. A constant table supplies the lower bound for `2^(j/256)`.
A degree-seven Horner polynomial approximates `exp(r ln(2))`.
The table and coefficients are integer floors from directed enclosures.

All terms are nonnegative. Rounding each product downward produces a
lower bound. Coefficient and product errors contribute at most two
Q2.62 units per Horner step, with earlier errors multiplied by
`r < 1/256`. The omitted Taylor terms add less than one unit.
The polynomial's enclosure is three units wide. The table factor is
below two and its enclosure is one unit wide. Their product and
the final downward truncation fit within sixteen units. The audit
rounds both endpoints to binary32 and checks that they agree.

The interval audit covers 555,089,918 nontrivial binary32 inputs on
both sides of zero, with no ambiguous intervals. Integer exponents
give exact powers of two. Magnitudes at most 2⁻²⁶ round to one.
Arguments at least 128 round to infinity, and arguments at most −150
round to zero, including the exact first-ulp midpoint. NaNs canonicalize.
The audit evaluates the fixed-point formula. RTL tests separately
exercise the implemented datapath and scheduling.

## Evidence

A standalone arithmetic test compares reciprocal and reciprocal square
root against independent integer midpoint searches for 10,250 inputs each.
It checks exponential against 7,431 directed MPFR witnesses. Fetched
tests compare both reference engines and RTL on exact six-cycle
writeback, simultaneous F issue and fault cancellation and drain.

```sh
cargo test --offline --test v1_fetched_approximation_rtl -- --nocapture
python3 scripts/generate_rtl_exp2.py --check --audit build/v1-rtl-exp2-domain-report.json
python3 scripts/generate_rtl_exp2.py --check --witnesses audits/v1-rtl-exp2-mpfr.txt --mpfr /lib64/libmpfr.so.6
python3 scripts/synthesize_core.py --v1-full-f
```

The synthesis report verifies sixteen reciprocal/root lanes and sixteen
exponential lanes. It checks structural errors, inferred memory ports
and latches. Board fit, clock frequency, power and physical execution
remain to be measured.
