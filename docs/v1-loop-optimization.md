# V1 automatic loop optimization

`compile-v1`, `compile-units-v1` and `strata-llc` accept
`--v1-loop-opt off|vector|dma|all`. The default is `off`. The opt-in
freestanding and native frontends preserve scalar loops for the STRATA
pass. The compiler independently verifies the relocated image and retries
with the passes disabled if lowering or verification fails.

The binary32 pass recognizes bounded, single-latch loops with unit-stride
arrays and up to 32 iterations. It proves local array extent and 32-byte
alignment, and checks destination/source aliasing for elementwise add,
subtract and multiply. Each guarded group handles eight elements. A
scalar tail handles the rest. The dot-product form computes eight products
at a time and adds each lane to the scalar accumulator in increasing
index order. It preserves separate binary32 rounding for multiplication
and addition. Equivalent index masks keep scalar address bounds visible
to the executable verifier, including on its widened loop edges.

The DMA pass recognizes one wrapping `u32` output row with two
coefficients and up to 24 columns. Scalar code uses
`__strata_v1_load_global64` on packed word pairs and selects the requested
32-bit lane. Each block of eight columns must follow the same affine
layout. The pass supports consecutive rows, row-major storage, and padded
panels, with either sign for the distance between rows or between panels.
It uses `dma.get` when the two rows are consecutive and `dma.get2d` to pack
strided rows into the existing 64-byte local panel. A loop-invariant Boolean
can select between two row strides in the same signed half of the word range.
Both choices must use the same first row and panel pitch.

Declare the DRAM range once using `__strata_v1_global_readonly(base, bytes)`.
The host keeps that range readable and immutable for the call. The
declaration generates no instruction. The pass checks its dominance,
constant range, overflow and the actual LLVM address expression for each lane. It
checks the full readable extent of both rows of every possible DMA panel,
including padding and both runtime stride choices. Non-affine layouts,
unsupported stride expressions and insufficient declarations retain the
scalar global-read loop. The executable verifier independently bounds
every strided source and the packed local lease.
Only live columns are stored. The two aligned panels have distinct checked
frame slots. After consuming the current DMA wait, the compiler starts
the next transfer before computing the current panel. At most one DMA is
outstanding in this schedule, and tag 0 is reused for the third panel
after the first wait consumes it. On a DMA error, the consuming wait
reports the architectural fault with earlier output still visible.

The verifier retains its memory, partition and expansion limits. Its 2D
address proof bounds the signed row endpoints and packed local extent.
It rules out a data-fault branch only when these bounds establish that every
possible address is valid. External errors still surface at the wait.

```sh
make build backend v1-native-frontends
python3 scripts/test_v1_loop_opt.py
python3 scripts/check.py --native-frontends
```

The [measurement report](../reports/v1-loop-opt-report.json) records the
two-engine scenarios, image digests, selected and declined optimizations,
cycles, code size, frame usage and inbound transfer bytes.
The [affine DMA report](../reports/v1-affine-dma-report.json) records exact
runtime geometry, scalar fallback coverage and same-delay comparisons for
the row-major and runtime-stride fixtures.
