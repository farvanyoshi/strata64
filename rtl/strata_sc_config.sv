// Accept a cache geometry only at a clean, unpinned quiet point. The
// deployment adapter grants the exact candidate local range.
module strata_sc_config #(
    parameter integer LOCAL_BYTES=524288,
    parameter integer ENTRY_BITS=11
) (
    input wire clk,reset,advance,accept_bundle,
    input wire configure,standalone,operand_poison,
    input wire core_quiet,cache_quiet,any_dirty,any_pinned,reserved_range,
    input wire [63:0] requested_base,requested_word,
    output wire candidate_enabled,
    output wire [21:0] candidate_bytes,
    output wire [4:0] cause,
    output wire accepted_config,
    output reg [63:0] active_base,
    output reg [3:0] active_line_shift,active_set_shift,
    output reg [2:0] active_ways,
    output reg active_lru,
    output reg [11:0] active_entries,
    output reg [21:0] active_bytes
);
    wire illegal,lru;
    wire [3:0] line_shift,set_shift;
    wire [2:0] ways;
    wire [11:0] entries,unused_sets;
    wire [10:0] unused_line_bytes,unused_global_bytes,unused_set_index,unused_entry_index;
    wire [63:0] unused_line,unused_start,unused_set_base,unused_way_base,unused_local;
    wire [3:0] unused_region;
    wire [9:0] unused_offset;
    wire [12:0] unused_set_bytes;
    wire unused_way_valid,unused_bad_address;
    strata_sc_geometry #(.LOCAL_BYTES(LOCAL_BYTES)) geometry(
        .config_base(requested_base),.config_word(requested_word),.config_illegal(illegal),
        .config_enabled(candidate_enabled),.config_lru(lru),
        .config_line_shift(line_shift),.config_set_shift(set_shift),.config_ways(ways),
        .config_line_bytes(unused_line_bytes),.config_sets(unused_sets),
        .config_entries(entries),.config_bytes(candidate_bytes),
        .active_base(64'b0),.active_line_shift(4'b0),.active_set_shift(4'b0),.active_ways(3'b0),
        .address(64'b0),.whole_line(1'b0),.dword(1'b0),.way(2'b0),
        .region(unused_region),.line_address(unused_line),.global_start(unused_start),
        .global_bytes(unused_global_bytes),.set_index(unused_set_index),.entry_index(unused_entry_index),
        .byte_offset(unused_offset),.local_set_base(unused_set_base),.local_way_base(unused_way_base),
        .local_address(unused_local),.local_set_bytes(unused_set_bytes),
        .way_valid(unused_way_valid),.bad_address(unused_bad_address)
    );

    assign cause=!configure ? 5'd0 : !standalone ? 5'd6 :
        (!core_quiet || !cache_quiet || any_dirty || any_pinned) ? 5'd7 :
        operand_poison ? 5'd3 :
        (illegal || 32'(entries)>(32'd1<<ENTRY_BITS)) ? 5'd6 :
        (candidate_enabled && !reserved_range) ? 5'd7 : 5'd0;
    assign accepted_config=!reset && advance && accept_bundle && configure && cause==0;

    always @(posedge clk)begin
        if(reset)begin
            active_base<=0;active_line_shift<=0;active_set_shift<=0;
            active_ways<=0;active_lru<=0;active_entries<=0;active_bytes<=0;
        end else if(accepted_config)begin
            active_base<=requested_base;
            active_line_shift<=line_shift;
            active_set_shift<=set_shift;
            active_ways<=ways;
            active_lru<=lru;
            active_entries<=entries;
            active_bytes<=candidate_bytes;
        end
    end
endmodule
