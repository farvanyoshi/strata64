# Inbound DMA staging component

`strata_dma_inbound` holds one inbound allocation and a payload SRAM sized
to the local store. It checks full local and global endpoints with widened
arithmetic, retains the write lease, and accepts ordered payload beats with
the active generation. A success response requires the complete payload.
A zero-byte command reserves a generation and bypasses address checks.

Once a wait has started and the payload is ready, the component emits
up to 32 bytes per core cycle. The final slice and publication indication
arrive on the same boundary. The independent local-store sink must keep
the service slices private until publication, including when debugger
reads occur or the next bundle reads the final slice on that boundary.
A terminal error retains the lease and produces no service slice.

The slice splitter forms masked writes for four local-store banks. An
unaligned 32-byte slice spans five words, so the starting bank can need
a second write. The splitter test checks every starting byte within the
bank group and every service width through 32 bytes against an independent
byte map.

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
```

The next integration connects `dma.get` and `dma.wait`, checks lease
conflicts at issue, and implements committed local visibility and a
same-boundary load path. The separate staging test establishes the
component contract.
