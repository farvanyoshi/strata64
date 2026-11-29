// Two leased slots share one DMA service. Each slot retains its own payload
// SRAM and generation and can target either local or instruction staging.
// External events follow launch order;
// clients may consume completed tags in either order.
module strata_dma_two_tags #(
    parameter integer LOCAL_BYTES=524288,
    parameter bit ALLOW_OUTBOUND=0,
    parameter bit ALLOW_LIST=0,
    parameter integer STAGE_BYTES=0
) (
    `include "rtl/strata_dma_tag_ports.svh"
);
    `include "rtl/strata_dma_tag_slots.svh"
endmodule
