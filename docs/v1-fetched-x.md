# Fetched V1 X-class RTL

The [X-class profile](../profiles/rtl-v1-x-fetch.json) runs all 15 V1
X-class instructions and the two I-class varint length helpers. It builds
on the [CRC32C and AES profile](v1-fetched-crypto.md) with `V1_X=1`. Select
`V1_ENCODING=1`, `V1_VECTOR=1`, and `V1_CRYPTO=1` as well. The trusted host
projects an approved image with
`ScalarFetchImage::from_verified_for(approval, FetchProfile::CompleteX)`.
The FPGA subset still runs one context in Mode F. The loader checks one
X slot, one F slot, the individual instruction forms and the existing
single-context restrictions.

| Instruction | Writeback |
|---|---:|
| `hmix`, `clmul`, `clmulh`, `pext`, `pdep`, `varint.d`, `varint.e` | Issue + 2 |
| `vmatchlen` | Issue + 3 |
| `sha256r`, `sha256msg` | Issue + 4 |
| `varint.len` | Issue + 2 |
| `varint.elen` | Issue + 1 |

The bit unit uses a carryless partial-product XOR array and a binary
rank tree for extraction and deposit. `vmatchlen` scans from byte zero
and returns 32 for equal vectors. All X operations use one issue slot
and fixed writeback timing, even when operations with different latencies
are issued on successive cycles.

The SHA unit processes two compression steps using the old destination
and the first two source words, or extends the 16-word input schedule by
eight words. Compression accepts numerical `K+W` words. The caller still
assembles message words, pads input and adds the initial chaining state
after compression. Compression, AES and scalar X paths can write back
together.

The varint decoder accepts nonminimal unsigned LEB128 and examines only
bytes zero through nine. It rejects a missing terminator or a tenth byte
greater than one. The encoder accepts values below `2^56`. The two length
instructions return zero for invalid input. Active `varint.d` and
`varint.e` instructions raise cause 4 on invalid input, including when
their destination is `r0`. The fault cancels every effect in the bundle.
Earlier fixed results drain. Structural faults, earlier memory faults
and later branch faults retain architectural priority.

Separate writeback paths handle scalar results at two and three cycles
and vector results at three and four cycles. Both I slots can also
produce a two-cycle length result. The verifier checks register and
writeback hazards before the host loads code. In this hardware profile
register contents are unpoisoned, with speculation and its poison
propagation reserved for a later profile.

## Validation

The fetched RTL, cycle engine and functional interpreter agree on
physical register state, complete local memory, issue, writeback,
publication and fault cycles. Independent checks include all 64
compression rounds and 48 generated schedule words for the SHA-256
`abc` known answer, the full zero-to-32-byte match range, 33 inputs
for the bit operations, and valid and invalid LEB128 encodings. The
compiled C and Rust workload gate checks empty, mixed, truncated and
overflowing varint streams.

```sh
make backend
cargo test --offline --test v1_fetched_x_rtl -- --nocapture
python3 scripts/test_v1_workload_compiler.py
python3 scripts/synthesize_core.py --v1-x
```

Coarse synthesis preserves the arithmetic units and instruction and
local-memory banks without unresolved structures or unintended latches.
Device mapping and timing are subsequent work.
