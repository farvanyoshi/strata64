// One cache issue lane. Addresses and transfers remain proposals until the
// whole bundle is accepted. Operation ordinals are shared by both M lanes.
module strata_sc_probe #(
    parameter integer LOCAL_BYTES=524288,
    parameter integer CORES=2
) (
    input wire active,dword,address_poison,store_poison,epoch_permitted,
    input wire reservation_conflict,transfer_ready,
    input wire [4:0] local_cause,remote_cause,
    input wire [2:0] operation,
    input wire [63:0] address,active_base,
    input wire [3:0] active_line_shift,active_set_shift,
    input wire [2:0] active_ways,
    input wire [21:0] active_bytes,
    input wire active_lru,
    input wire [255:0] set_backing,
    input wire [11:0] set_flags,
    input wire [7:0] lru_ranks,
    input wire [1:0] rr_head,
    output wire lookup,store,transfer,all_sets,
    output wire [10:0] set_index,first_entry,
    output wire [63:0] global_start,lease_base,
    output wire [10:0] global_bytes,
    output wire [21:0] lease_bytes,
    output wire lease_write,
    output wire [3:0] region,
    output wire hit,hit_pinned,
    output wire [1:0] hit_way,victim_way,
    output wire [10:0] hit_entry,victim_entry,
    output wire [63:0] hit_address,victim_local,victim_backing,
    output wire victim_resident,victim_dirty,
    output wire management_write,
    output wire [2:0] management_flags,
    output reg [4:0] cause,
    output reg cause_address_valid,
    output reg [63:0] cause_address
);
    localparam [2:0] LOAD=0, STORE=1, FILL=2, FLUSH=3, PIN=4, UNPIN=5, INVALIDATE=6;
    assign store=operation==STORE;
    assign lookup=operation==LOAD || store;
    assign all_sets=operation==FLUSH;
    wire fill=operation==FILL;
    assign transfer=fill || all_sets;
    wire pin=operation==PIN;
    wire invalidate=operation==INVALIDATE;
    wire valid_operation=operation<=INVALIDATE;

    wire [63:0] line_address,set_base,unused_way_base,unused_local;
    wire [12:0] set_bytes;
    wire [9:0] byte_offset;
    wire bad_address,unused_way_valid;
    wire unused_illegal,unused_enabled,unused_lru;
    wire [3:0] unused_line_shift,unused_set_shift;
    wire [2:0] unused_ways;
    wire [10:0] unused_line_bytes;
    wire [11:0] unused_sets,unused_entries;
    wire [21:0] unused_bytes;
    strata_sc_geometry #(.LOCAL_BYTES(LOCAL_BYTES),.CORES(CORES)) geometry(
        .config_base(64'b0),.config_word(64'b0),.config_illegal(unused_illegal),
        .config_enabled(unused_enabled),.config_lru(unused_lru),
        .config_line_shift(unused_line_shift),.config_set_shift(unused_set_shift),.config_ways(unused_ways),
        .config_line_bytes(unused_line_bytes),.config_sets(unused_sets),
        .config_entries(unused_entries),.config_bytes(unused_bytes),
        .active_base(active_base),.active_line_shift(active_line_shift),
        .active_set_shift(active_set_shift),.active_ways(active_ways),
        .address(address),.whole_line(!lookup),.dword(dword),.way(2'b0),
        .region(region),.line_address(line_address),.global_start(global_start),
        .global_bytes(global_bytes),.set_index(set_index),.entry_index(first_entry),
        .byte_offset(byte_offset),.local_set_base(set_base),.local_way_base(unused_way_base),
        .local_address(unused_local),.local_set_bytes(set_bytes),
        .way_valid(unused_way_valid),.bad_address(bad_address)
    );
    assign lease_base=all_sets ? active_base : set_base;
    assign lease_bytes=all_sets ? active_bytes : 22'(set_bytes);
    assign lease_write=store || (!lookup && !all_sets);

    wire [3:0] valid,dirty,pinned;
    for(genvar way=0;way<4;way=way+1)begin:flags
        assign {pinned[way],dirty[way],valid[way]}=set_flags[way*3 +:3];
    end
    wire hit_dirty,can_pin,victim_available;
    wire [7:0] unused_next_ranks;
    wire [1:0] unused_next_head;
    strata_sc_ways match_ways(
        .ways_minus_one(active_ways[1:0]-2'd1),.lru(active_lru),
        .address(line_address),.way_addresses(set_backing),.way_valid(valid),
        .way_dirty(dirty),.way_pinned(pinned),.lru_ranks(lru_ranks),.rr_head(rr_head),
        .touch(1'b0),.touch_fill(1'b0),.touch_way(2'b0),.hit(hit),.hit_way(hit_way),
        .hit_dirty(hit_dirty),.hit_pinned(hit_pinned),.can_pin(can_pin),
        .victim_available(victim_available),.victim_way(victim_way),.victim_resident(victim_resident),
        .victim_dirty(victim_dirty),.victim_address(victim_backing),
        .next_lru_ranks(unused_next_ranks),.next_rr_head(unused_next_head)
    );
    assign hit_entry=first_entry+11'(hit_way);
    assign victim_entry=first_entry+11'(victim_way);
    wire [63:0] hit_line=set_base+(64'(hit_way)<<active_line_shift);
    assign hit_address=hit_line | 64'(byte_offset);
    assign victim_local=set_base+(64'(victim_way)<<active_line_shift);
    assign management_write=hit && (pin || operation==UNPIN || invalidate);
    assign management_flags=invalidate ? 3'b0 : {pin,hit_dirty,1'b1};

    always @* begin
        cause=0;
        cause_address=0;
        cause_address_valid=0;
        if(active)begin
            if(!valid_operation)cause=5'd6;
            else if(active_ways==0 || !epoch_permitted)cause=5'd7;
            else if(!all_sets && address_poison)cause=5'd3;
            else if(reservation_conflict)cause=5'd7;
            else if(local_cause!=0)begin
                cause=local_cause;
                cause_address=lease_base;
                cause_address_valid=1;
            end else if(!all_sets && bad_address)begin
                cause=5'd1;
                cause_address=global_start;
                cause_address_valid=1;
            end else if((lookup || fill) && region==4'd2 && remote_cause!=0)begin
                cause=remote_cause;
                cause_address=global_start;
                cause_address_valid=1;
            end else if(store && store_poison)cause=5'd3;
            else if((pin && !can_pin) || (invalidate && hit && (hit_dirty || hit_pinned)) ||
                    (fill && !hit && !victim_available) || (transfer && !transfer_ready))
                cause=5'd7;
        end
    end
endmodule
