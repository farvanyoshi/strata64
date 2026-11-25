# Fetched V1 CRC32C and AES RTL

The [crypto profile](../profiles/rtl-v1-crypto-fetch.json) extends the
[vector profile](v1-fetched-vector.md) with one X slot. Select it with
`V1_ENCODING=1`, `V1_VECTOR=1`, and `V1_CRYPTO=1`. It runs one reset context
in Mode F with the 32,768-syllable instruction store and 512 KiB local store.

| Instruction | Issue interval | Writeback |
|---|---:|---:|
| `crc32c` | 1 cycle | Issue + 2 |
| `aesenc`, `aesenclast`, `aesdec`, `aesdeclast` | 1 cycle | Issue + 3 |

CRC uses a parallel XOR network derived from the reflected Castagnoli
polynomial. It updates the low 32 bits of the scalar seed with eight input
bytes in little-endian order and zero-extends the result. The instruction
takes the seed and data as supplied, so a protocol that complements the
CRC performs those steps in software.

AES processes both 128-bit halves of the vector in parallel, using
column-major bytes and a round key in each half. The first stage applies
row permutation and byte substitution. Forward and inverse substitution
share the standard forward S-box using inverse affine transforms. The
second stage applies the selected column transform and XORs the supplied
round key. Final rounds bypass the column transform. Software supplies
expanded keys, with inverse mix applied to the intermediate decryption
keys. The instructions implement individual rounds. Key expansion,
padding and block chaining are software operations.

The scalar CRC and vector AES writeback paths are independent, so they can
publish together when a CRC follows an AES round. M, I and F retain their
existing timing. Predication and whole-bundle cancellation prevent a
disabled or faulting operation from entering either pipeline. Older
accepted results drain before host fault service. A CRC destination of
`r0` discards the result without holding a pending writeback.

The trusted host obtains code and return permissions via
`ScalarFetchImage::from_verified_for(approval, FetchProfile::Crypto)`.
The projection requires an already verified reference image and checks
the single-context hardware limits, including one X slot and this
instruction subset. The existing scalar and vector projections reject X
instructions. [The full X profile](v1-fetched-x.md) adds SHA-256, varint and the other
X operations. The cycle schedule fixes instruction latency. Physical
side-channel properties require separate measurements.

## Validation

The differential harness compares both software engines and the full-size
RTL on registers, local memory, issue cycles, writebacks, store publications
and fault boundaries. Independent checks cover all 96 CRC input basis
vectors, 64 AES vector rounds covering every substitution input, and
two-block AES-128 encrypt/decrypt known answers. A seven-operation bundle
exercises all issue classes. At a common writeback boundary, two vector
loads, binary32 arithmetic, one AES round and one CRC result all publish.
Additional cases cover inactive guards, writes to `r0`, cancellation,
drain, profile rejection and native transfer after X issue.

The compiled workload gate runs the existing C and Rust CRC and AES kernels
in 16 scenarios. CRC covers zero bytes, a short input, the eight-byte
instruction width and scalar tails. AES covers zero, one and two blocks
and checks that bytes beyond the live output retain their canaries.

```sh
make backend
cargo test --offline --test v1_fetched_rtl fetched_crypto -- --nocapture
python3 scripts/test_v1_workload_compiler.py
python3 scripts/synthesize_core.py --v1-crypto
```

Coarse synthesis records one CRC unit, two AES half-round datapaths, and
the inherited instruction and local-memory banks. The report checks for
unintended latches and structural problems. Device-specific implementation,
clock frequency, area, power and board execution remain to be measured.
