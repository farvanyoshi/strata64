# Fetched V1 speculative loads and poison

The [poison profile](../profiles/rtl-v1-poison-fetch.json) adds `ld.s` and
`chk.s` to the single-context store-buffer profile. A speculative local
access that fails its alignment or range check schedules a zero, poisoned
scalar value at issue+3. It does not read SRAM. A valid access publishes
ordinary data at the same boundary. A poisoned base faults before address
checking. A taken `chk.s` uses a three-cycle transfer to its verified
recovery target. An unpoisoned source or false guard costs one cycle.

Each physical scalar and vector register has one poison bit. The data
pipelines retain that bit alongside the issue-time physical destination,
including when the bundle rotates. Computed poisoned values are zero.
Moves and scalar selection copy the consumed value and poison, and a scalar
selection can ignore a poisoned unselected operand. An active poisoned
comparison forces both mapped predicate results to zero, including when
another operation reduces the same pair with OR. Poison bypasses numerical
parsing faults. Stores, addresses and control writes reject poisoned operands.

The core resolves dynamic memory faults in M-slot order after structural
validation. Two testbench-only malformed schedules exercise both orders of
a poisoned address and an invalid ordinary access. The public verifier
rejects those programs for unchecked dependence. The positive fixtures use
normal verified loading and compare exact poisoned and unpoisoned
writebacks, final flags and control-flow timing with both reference engines.

## Reproducing the evidence

```sh
cargo test --locked --test v1_fetched_poison_rtl -- --nocapture
python3 scripts/synthesize_core.py --v1-poison
python3 scripts/check.py --native-frontends
```

The tests exercise scalar and vector arithmetic, poison across the F- and
X-slot latencies, predicate reductions, three varint forms, clean and taken
checks, cancellation and delayed physical loads under rotation. The
synthesis report accounts for the 64 scalar and 32 vector poison bits.
Alias-validation instructions and ACT state enter through a later profile.
