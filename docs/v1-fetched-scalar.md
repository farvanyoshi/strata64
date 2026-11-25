# Fetched V1 scalar RTL profile

The `rtl-v1-scalar-fetch` profile runs one reset context in Mode F with
V1 syllable addresses and reference timing. It has a 32,768-syllable
instruction store, a 512 KiB local store, two M slots, two I slots and one
B slot. Its subset includes ordinary scalar integer operations, simple
scalar local loads and stores, predicate pairs, native calls with a return
whitelist, prepared transfers, and counted loops. The legacy fetched
core profile retains its original encoding.

The trusted host obtains a `ScalarFetchImage` from an authoritative
`VerifiedDeployment`. The adapter validates the profile, reset entry,
code region, instruction forms and per-bundle capacity. It exposes
the native V1 syllables and the complete 32,768-bit return permission map
for stopped-state loading. Initial data in this profile comes from
reset/bootstrap code. Hosted traps, installed-epoch replacement, DMA,
cache, vector and FP issue, and additional contexts require later
profiles. The optional [V1 vector profile](v1-fetched-vector.md) adds
aligned vector memory and binary32 execution.

The simulation fixture checks the original verified image in both
reference engines and in the full-capacity fetched RTL. It compares
issue cycles and PCs, writeback values and cycles, store publications,
registers, the loop counter, all local memory, and fault detection and
drain boundaries. Cycle one is the first accepted issue after the
synchronous startup fetch.

```sh
make backend
cargo test --offline --test v1_fetched_rtl
verilator --lint-only -Wall -Wno-UNUSEDPARAM -Irtl --top-module strata_scalar_core -GV1_ENCODING=1 rtl/strata_scalar_core.sv rtl/strata_scalar_issue.sv
python3 scripts/synthesize_core.py --v1
```

The Yosys report checks 16 instruction banks with two synchronous
read paths per bank, two synchronous local-store compute reads, a
32,768-bit return map, and zero latches or unresolved structures.
Physical FPGA fit, clock frequency, power and board execution remain
unmeasured.
