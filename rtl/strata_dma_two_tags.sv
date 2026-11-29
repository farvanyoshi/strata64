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
    localparam bit ALLOW_CACHE=0;
    localparam integer CACHE_ENTRIES=1,ENTRY_BITS=1;
    wire command_cache=1'b0,cache_victim_dirty=1'b0,cache_read_ready=1'b0;
    wire [1:0] cache_kind=2'b0;
    wire [3:0] cache_line_shift=4'b0;
    wire cache_victim_entry=1'b0,cache_dirty_entries=1'b0;
    wire [63:0] cache_victim_backing=0,cache_lease_base=0,cache_lease_bytes=0,cache_read_backing=0;
    wire cache_requires_fabric,cache_read_valid,offer_cache,cache_read_entry,cache_fetch_valid;
    wire [63:0] cache_read_address,cache_fetch_source;
    wire [9:0] cache_read_offset;
    wire cache_read_next_valid,cache_read_next_tag,cache_read_next_entry;
    wire [127:0] cache_read_next_generation;
    wire [63:0] cache_read_next_address;
    wire [9:0] cache_read_next_offset;
    wire [10:0] cache_fetch_extent;
    wire cache_clear_dirty,service_cache,cache_publish,cache_publish_entry;
    wire unused_cache = &{1'b0,cache_requires_fabric,cache_read_valid,offer_cache,cache_read_entry,
        cache_fetch_valid,cache_read_address,cache_fetch_source,cache_read_offset,cache_fetch_extent,
        cache_read_next_valid,cache_read_next_tag,cache_read_next_entry,
        cache_read_next_generation,cache_read_next_address,cache_read_next_offset,
        cache_clear_dirty,service_cache,cache_publish,cache_publish_entry};
    `include "rtl/strata_dma_tag_slots.svh"
endmodule
