# Two-tag inbound DMA on fetched V1 RTL

`strata_dma_inbound` holds one inbound allocation and a payload SRAM sized
to the local store. It retains the write lease and accepts ordered payload
beats with the active generation. A success response requires the complete
payload. A zero-byte command reserves a generation and bypasses address checks.

Once a wait has started and the payload is ready, the component emits
up to 32 bytes per core cycle. The final slice and publication indication
arrive on the same boundary. The independent local-store sink must keep
the service slices private until publication, including when debugger
reads occur or the next bundle reads the final slice on that boundary.
A terminal error retains the lease and produces no service slice. Its
confirmed prefix must be zero, even after the fabric stages payload bytes.

The slice splitter forms masked writes for four local-store banks. An
unaligned 32-byte slice spans five words, so the starting bank can need
a second write. The splitter test checks every starting byte within the
bank group and every service width through 32 bytes against an independent
byte map.

The [fetched profile](../profiles/rtl-v1-dma-get-fetch.json) connects this
path to `dma.get`, `dma.get2d` and `dma.wait` for `d0` and `d1` in one
Mode F or T context. It accepts DRAM and shared sources. The geometry
unit checks the packed size, the signed final-row address, the source
envelope and the packed local endpoint before allocation. The request
exports the first-row address, row count, row width and signed stride.
The trusted fabric reads rows in order and submits the packed payload at
consecutive byte offsets. Zero stride repeats the same source row. The
issue path checks the active lease and
the new command's footprint before any overlapping local access. A completion
that ties with service can supply its final ingress beat on that boundary.
The clocked memory path uses masked service writes, an undo view for debug
reads, and a bypass for local loads on the publication edge. An ordinary
store issued on that edge takes precedence for the bytes it writes.

The tags each hold a generation and a disjoint lease and share one local
publication path. Ingress can alternate between tags while terminal
responses follow command sequence order. A consuming wait can release
its tag in time for a fresh generation on that same issue boundary.
The projection allows one DMA command per bundle alongside ordinary work.

In Mode T the wait captures the configured DMA budget at issue. Service
can finish before the deadline, with the data remaining private until the
deadline's publication boundary. Service on that boundary counts toward
completion. A deadline miss halts with the original lease and the committed
memory view intact, even if part of the payload reached the physical SRAM.

The component test exercises unaligned destinations, short final beats,
ingress tied with completion and service, stale generations, out-of-range
endpoints, same-edge reuse, and failure retention. It can run independently
of fetched issue.

```sh
mkdir -p build
iverilog -g2012 -s tb_dma_inbound -o build/dma-inbound.vvp rtl/strata_dma_inbound.sv rtl/tb_dma_inbound.sv
vvp build/dma-inbound.vvp
iverilog -g2012 -s tb_dma_service_split -o build/dma-split.vvp rtl/strata_dma_service_split.sv rtl/tb_dma_service_split.sv
vvp build/dma-split.vvp
iverilog -g2012 -s tb_dma_geometry -o build/dma-geometry.vvp rtl/strata_dma_geometry.sv rtl/tb_dma_geometry.sv
vvp build/dma-geometry.vvp
cargo test --locked --test v1_fetched_dma_rtl -- --nocapture
python3 scripts/synthesize_core.py --v1-dma-get
```

The fetched tests compare early and delayed completion, a partial inbound
error, zero-length transfers, and loads and stores at publication against
both reference engines. Timed cases cover early service, completion on the
deadline, a timeout after partial service, and an error arriving before its
publication boundary. The 2D cases compare packed bytes and cycle traces
for positive, negative and zero strides and check cancellation when the
source or local destination crosses its region boundary. A concurrent
fixture exercises reordered responses, same-cycle reuse and stale
generations. Each tag's dedicated payload SRAM and the shared undo memory
hold 512 KiB apiece. Device-specific mapping must supply the two masked
writes and undo reads per bank required by unaligned service. The
[duplex](v1-outbound-dma.md) and [list-DMA](v1-dma-lists.md) profiles build
on this staging path.
