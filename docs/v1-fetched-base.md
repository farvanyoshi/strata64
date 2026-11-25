# Fetched V1 base integer and local memory

The [base profile](../profiles/rtl-v1-base-fetch.json) extends the complete F
and X profile with all 50 I-class instructions that do not use the special
register interface and all 14 ordinary local-memory operations. It uses a
single reset context running verified V1 code at reference timing.

Both I slots implement signed and unsigned comparisons, all four comparison
modes, explicit predicate logic, shifts and rotations, bit-field extraction and
insertion, and predicate selection. The operands and guards read the
pre-issue predicate bank. Paired AND or OR reductions combine all active
contributors and issue one write per predicate at the next boundary.
An inactive unc comparison writes a zero pair at the same boundary.

Scalar byte, halfword, word and doubleword instructions accept the V1
base-only, scaled post-increment, signed 16-bit byte-increment and signed
28-bit offset forms. A successful post-increment writes the base after one
cycle and load data after three. Alignment, overflow and bounds checks
precede all issue effects. Stores use byte enables within the addressed
64-bit word.

Both M slots can issue eight-lane gathers on consecutive cycles, including
when every lane addresses the same bank. The core checks all 65-bit effective
addresses before issue. Registered selectors combine the synchronous SRAM
responses into the five-cycle vector result. This path is independent of
three-cycle vector loads, so both gather and both load results can publish
at a common boundary. A fault in one gather lane cancels the whole bundle.
An older gather retains its issue-time bytes and drains before fault service.

## Reproducing the evidence

```sh
cargo test --locked --test v1_fetched_base_rtl -- --nocapture
python3 scripts/synthesize_core.py --v1-base
python3 scripts/check.py --native-frontends
```

The fixtures compare issue and exact writeback times, predicates, all
registers, the full local store and saved faults with both reference engines.
Independent expected values cover signed extrema, full-width fields,
all comparison modes, partial stores, narrow sign extension, the load/base
timing split and gather lane order. Fault cases exercise misaligned scalar
and gather addresses and an overflowing gather sum. The encoded gather
fixture uses provable broadcast offsets within its declared local arena.

Coarse synthesis exposes four local SRAM banks with 18 synchronous compute
read ports per bank and an asynchronous debug read. Sixteen of the ports
are dedicated to gather, keeping the two ordinary read paths independent.
The memory capacity is 512 KiB and the instruction SRAM retains two
synchronous ports per bank. Mapping this port count to a device and measuring
frequency, fit and power require device-specific implementation.
