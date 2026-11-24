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
coefficients and up to 24 columns. The packed RHS uses a 64-byte DRAM
record for each eight-column panel, with the two 32-byte rows stored
consecutively. Scalar code uses `__strata_v1_load_global64` on packed
word pairs and selects the requested 32-bit lane.

Declare the DRAM range once using `__strata_v1_global_readonly(base, bytes)`.
The host keeps that range readable and immutable for the call. The
declaration generates no instruction. The pass checks its dominance,
constant range, overflow and the actual LLVM address expression for each lane. It
checks the full readable extent of every DMA record, including padding.
Only live columns are stored. The two aligned panels have distinct checked
frame slots. After consuming the current DMA wait, the compiler starts
the next transfer before computing the current panel. At most one DMA is
outstanding in this schedule, and tag 0 is reused for the third panel
after the first wait consumes it. On a DMA error, the consuming wait
reports the architectural fault with earlier output still visible.

The verifier retains its independent checker, memory limits and expansion
budget. The shared per-context partition cap is 8,192 so validation can
cover asynchronous wait phases for the generated and original loops.

```sh
make build backend v1-native-frontends
python3 scripts/test_v1_loop_opt.py
python3 scripts/check.py --native-frontends
```

The [measurement report](../reports/v1-loop-opt-report.json) records the
two-engine scenarios, image digests, selected and declined optimizations,
cycles, code size, frame usage and inbound transfer bytes.
