// Cache-enabled DMA scheduler. Issue supplies checked geometry and a
// captured cache reservation. The core applies execution-epoch checks before
// driving fabric events, as for the ordinary two-tag profile.
module strata_dma_cache_tags #(
    parameter integer LOCAL_BYTES=524288,
    parameter bit ALLOW_OUTBOUND=1,
    parameter bit ALLOW_LIST=1,
    parameter integer STAGE_BYTES=0,
    parameter integer CACHE_ENTRIES=2048,
    localparam integer ENTRY_BITS=CACHE_ENTRIES>1 ? $clog2(CACHE_ENTRIES) : 1
) (
    `include "rtl/strata_dma_tag_ports.svh"
    ,
    input wire command_cache,
    input wire [1:0] cache_kind, // 0 resident fill, 1 fill miss, 2 flush
    input wire [3:0] cache_line_shift,
    input wire [ENTRY_BITS-1:0] cache_victim_entry,
    input wire cache_victim_dirty,
    input wire [63:0] cache_victim_backing,cache_lease_base,cache_lease_bytes,
    input wire [CACHE_ENTRIES-1:0] cache_dirty_entries,
    output wire cache_requires_fabric,

    // A read grant names the current entry and selected LS slice. The
    // directory provides the external backing for a flush on that grant.
    input wire cache_read_ready,
    input wire [63:0] cache_read_backing,
    output wire cache_read_valid,offer_cache,
    output wire [ENTRY_BITS-1:0] cache_read_entry,
    output wire [63:0] cache_read_address,
    output wire [9:0] cache_read_offset,
    // Capture this tuple and its synchronous LS beat together. Match it
    // against the current cache head and offer identity before granting it.
    output wire cache_read_next_valid,cache_read_next_tag,
    output wire [127:0] cache_read_next_generation,
    output wire [ENTRY_BITS-1:0] cache_read_next_entry,
    output wire [63:0] cache_read_next_address,
    output wire [9:0] cache_read_next_offset,
    output wire cache_fetch_valid,
    output wire [63:0] cache_fetch_source,
    output wire [10:0] cache_fetch_extent,

    output wire cache_clear_dirty,service_cache,cache_publish,
    output wire [ENTRY_BITS-1:0] cache_publish_entry
);
    localparam bit ALLOW_CACHE=1;
    if(!ALLOW_OUTBOUND)begin:invalid_cache_service
        initial $fatal(1,"cache tags need the duplex DMA service");
    end
    `include "rtl/strata_dma_tag_slots.svh"
endmodule
