# Fetched V1 vector RTL profile

The [fetched vector profile](../profiles/rtl-v1-vector-fetch.json) runs one
reset context in Mode F at reference timing. Enable it with
`V1_ENCODING=1` and `V1_VECTOR=1`. It has two M slots, two I slots, one F
slot and one B slot. The instruction store has 32,768 syllables and the
local store has 512 KiB. Both legacy and V1 scalar configurations retain
their original issue widths and encodings.

The new instructions are `vld`, `vst`, binary32 `fadd`, `fsub`, `fmul`,
`fma`, `vadd`, `vsub`, `vmul`, `vfma`, `vbcast` and `vext`. The F slot
accepts one operation per cycle. Binary32 arithmetic writes back after
four cycles. Broadcast and extract use one cycle. Vector registers
`v0` through `v31` are 256 bits each. The scalar F instructions use the
lowest arithmetic lane and zero-extend their results in the scalar file.

The binary32 pipeline uses integer significands. The first stage forms
the exact product or captures the input significands. The second stage
aligns and combines signed magnitudes. The 56-bit window keeps both
terms exact when the exponent difference is at most seven. At greater
separation the larger term has at least seven low zero bits and
subtraction can remove at most one leading bit. Jamming discarded
nonzero bits at the bottom of the window retains the side of a rounding
midpoint. The third stage rounds once, including subnormal results, and
packs the result before writeback. Both FMA forms use a single final
rounding and support implicit or explicit accumulators. NaNs, infinities
and signed zeros follow the [V1 numerical contract](spec/numerics.md).

Each 32-byte local line spans four SRAM banks. Each bank has two
synchronous compute read paths, so either M slot can load an entire
aligned line or operate on a scalar word in the selected bank. Vector
load data writes back at issue plus three, vector stores publish at plus
one, and post-increment base updates write back independently at plus
one. Both M lanes share the store-overlap check. Bounds checks use the
unwrapped effective address. A rejected bundle cancels its scalar,
vector, memory and post-increment effects, while earlier accepted
pipelines drain. There is no bank-conflict stall in this profile.

The trusted host uses
`ScalarFetchImage::from_verified_for(approval, FetchProfile::Binary32)`.
The adapter checks V1 approval, the executable layout and the profile's
instructions, types and capacity before exposing code and the full return
bitmap. It accepts only one shared image and one reset entry at PC 0.
The host applies the same stopped-state loading and fault-repair protocol
as the [V1 scalar profile](v1-fetched-scalar.md). A trusted test host can
seed aligned chunks of local memory for the same scenario used by both
software engines. Installed-epoch replacement, hardware handlers,
speculative/poison-producing instructions, DMA, the data cache and other
F and X operations are outside this profile. See the optional
[crypto profile](v1-fetched-crypto.md) for CRC32C and AES.

The differential tests compare issue cycles and PCs, physical scalar and
vector writebacks, store publications, all registers and local memory,
total cycles and saved fault detection and drain cycles. The encoded
fixture tests dual-M issue, simultaneous F and M vector writebacks,
negative offsets, post-increments, false guards and fully pipelined
arithmetic. The C elementwise kernel and the native C/Rust elementwise
and ordered-dot kernels execute zero, eight and nine elements to cover no
work, an eight-lane group and a scalar tail. A separate seeded
30,804-case test compares the arithmetic pipeline with host binary32
arithmetic and fused multiply-add.

```sh
make backend
cargo test --offline --test v1_fetched_rtl -- --nocapture
python3 scripts/test_v1_loop_opt.py  # native Clang and rustc required
python3 scripts/synthesize_core.py --v1-vector
```

Coarse synthesis checks four synchronous local-store banks, both
instruction-read paths per bank, eight arithmetic lanes and 8,192 bits of
vector registers with zero latches and unresolved structures. The SRAM
write ports, debug reads and register ports still require device-specific
mapping. FPGA frequency, fit, power and board execution are unmeasured.
