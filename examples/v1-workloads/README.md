# Compiled STRATA-64 V1 reference workloads

`workloads.c` and `workloads.rs` expose the same entry points for the
single-context reference deployment. The acceptance harness initializes the
addresses below before entering an image. All words and lanes are little
endian. The examples use fixed local-store windows and bounds tailored to
these fixtures.

| Entry | Local inputs | Result |
|---|---|---|
| `dot` | Count at `0x4000` (low five bits), f32 lanes at `0x4100` and `0x4200` | f32 bits in r8 and at `0x4400`. Groups of eight use vector FMA and a balanced reduction. The remainder uses scalar FMA. |
| `matmul` | Rows and depth at `0x5000` and `0x5008` (low two bits), i32 A rows at `0x5100` (16-byte stride), padded B rows at `0x5200` (64-byte stride) | Ten i32 columns per row at `0x5500` with 64-byte stride. A 1×8 tile handles the main columns, and two lanes are written on the final tile. |
| `varint` | Length at `0x6000` (low six bits), data followed by zero padding in the 128-byte buffer at `0x6100` | Up to eight (value, length) pairs at `0x6200`. r8 is the record count on success or all ones for truncation. An overflowing record raises a Varint fault. |
| `crc` | Length at `0x7000` (low four bits), bytes at `0x7100` | CRC32C in r8. A full eight-byte word uses the CRC instruction, and the tail uses the scalar polynomial recurrence. |
| `aes` | Block count at `0x7200` (zero, one or two), blocks at `0x7300`, replicated AES-128 round keys at `0x7500` | The requested ciphertext blocks at `0x7800`. The vector holds two AES blocks. |
| `dma_copy` | Mode at `0x8000`, data at DRAM byte 512 | Mode 0 copies zero bytes, mode 1 copies 96 bytes to overlapping DRAM byte 544, and mode 2 copies 96 bytes to DRAM byte 1024. |
| `pointer_chase` | First link and step budget at `0x9000` and `0x9008`, aligned 64-bit link words in DRAM bytes 0–63 | XOR of visited addresses in r8. The walk stops on a null link or after the low three bits of the budget. |

The [test runner](../../scripts/test_v1_workload_compiler.py) builds both
sources, verifies the images and compares both engines' state and ordered
traces with the same memory and external event stream. The independent
oracles check results and expected writes, including untouched output
padding. DMA and pointer chasing replay from checkpoints with live requests.
For individually compiling an entry, use `compile-v1` with `--regalloc global`.
The test runner enables `--control-flow counted` on Rust to preserve loops
through the Rust frontend. The report records any counted-lowering fallback.
