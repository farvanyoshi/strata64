// C1 configuration decode and independent address mapping for an active cache.
// Issue logic checks privilege, poison, ownership, leases and set reservations.
module strata_sc_geometry #(
    parameter integer LOCAL_BYTES=524288,
    parameter integer CORES=2,
    parameter [63:0] DRAM_BYTES=64'd1073741824,
    parameter [63:0] SHARED_BYTES=64'd33554432
) (
    input wire [63:0] config_base,config_word,
    output wire config_illegal,config_enabled,config_lru,
    output wire [3:0] config_line_shift,config_set_shift,
    output wire [2:0] config_ways,
    output wire [10:0] config_line_bytes,
    output wire [11:0] config_sets,config_entries,
    output wire [21:0] config_bytes,
    input wire [63:0] active_base,
    input wire [3:0] active_line_shift,active_set_shift,
    input wire [2:0] active_ways,
    input wire [63:0] address,
    input wire whole_line,dword,
    input wire [1:0] way,
    output wire [3:0] region,
    output wire [63:0] line_address,global_start,
    output wire [10:0] global_bytes,set_index,entry_index,
    output wire [9:0] byte_offset,
    output wire [63:0] local_set_base,local_way_base,local_address,
    output wire [12:0] local_set_bytes,
    output wire way_valid,bad_address
);
    wire [3:0] requested_line_shift=config_word[3:0];
    wire [3:0] requested_set_shift=config_word[7:4];
    wire [2:0] requested_ways={1'b0,config_word[9:8]}+3'd1;
    wire [10:0] requested_line=11'd1<<requested_line_shift;
    wire [9:0] requested_line_mask=10'(requested_line-11'd1);
    // These widths retain the largest exceptional geometry with valid
    // exponents, so exceeding the entry capacity cannot wrap to zero.
    wire [13:0] requested_entries=14'(requested_ways)<<requested_set_shift;
    wire [23:0] requested_bytes=24'(requested_entries)<<requested_line_shift;
    wire [64:0] requested_end={1'b0,config_base}+65'(requested_bytes);
    wire enable=config_word[11];
    wire bad_enabled_geometry=requested_line_shift<4'd6 || requested_line_shift>4'd10 ||
        requested_set_shift>4'd11 || requested_entries>14'd2048 ||
        (config_base[9:0] & requested_line_mask)!=10'd0 || requested_end>65'(LOCAL_BYTES);
    assign config_illegal=config_word[63:12]!=52'd0 ||
        (enable ? bad_enabled_geometry : config_base!=64'd0 || config_word[10:0]!=11'd0);
    assign config_enabled=enable && !config_illegal;
    assign config_lru=config_enabled && config_word[10];
    assign config_line_shift=config_enabled ? requested_line_shift : 4'd0;
    assign config_set_shift=config_enabled ? requested_set_shift : 4'd0;
    assign config_ways=config_enabled ? requested_ways : 3'd0;
    assign config_line_bytes=config_enabled ? requested_line : 11'd0;
    assign config_sets=config_enabled ? 12'd1<<requested_set_shift : 12'd0;
    assign config_entries=config_enabled ? requested_entries[11:0] : 12'd0;
    assign config_bytes=config_enabled ? requested_bytes[21:0] : 22'd0;

    // The active fields come from a previous successful configuration. A
    // disabled cache has zero ways. Tag matching uses the full aligned raw
    // address, including the region and remote core/owner fields.
    wire [10:0] line_bytes=11'd1<<active_line_shift;
    wire [9:0] line_mask=10'(line_bytes-11'd1);
    wire [10:0] set_mask=11'((12'd1<<active_set_shift)-12'd1);
    assign byte_offset=address[9:0] & line_mask;
    assign line_address={address[63:10],address[9:0] & ~line_mask};
    assign set_index=11'(address[20:0]>>active_line_shift) & set_mask;

    wire [10:0] first_entry=set_index*11'(active_ways);
    assign entry_index=first_entry+11'(way);
    assign way_valid={1'b0,way}<active_ways;
    assign local_set_base=active_base+64'(21'(first_entry)<<active_line_shift);
    assign local_set_bytes=13'(active_ways)<<active_line_shift;
    assign local_way_base=active_base+64'(21'(entry_index)<<active_line_shift);
    // A configured base and every line displacement are line-aligned.
    assign local_address=local_way_base | 64'(byte_offset);

    // Lookups check the referenced word. Fill and tag operations check the
    // entire aligned line. This produces the span and fault address used by
    // the operation, without granting remote-local ownership.
    wire [10:0] lookup_bytes=dword ? 11'd8 : 11'd4;
    wire misaligned=address[1:0]!=2'b00 || (dword && address[2]);
    wire [10:0] lookup_end={1'b0,byte_offset}+lookup_bytes;
    assign region=address[63:60];
    assign global_start=whole_line ? line_address : address;
    assign global_bytes=whole_line ? line_bytes : lookup_bytes;
    wire [64:0] global_end={5'b0,global_start[59:0]}+65'(global_bytes);
    wire [32:0] remote_end={1'b0,global_start[31:0]}+33'(global_bytes);
    wire in_region=(region==4'd0 && global_end<={1'b0,DRAM_BYTES}) ||
        (region==4'd1 && global_end<={1'b0,SHARED_BYTES}) ||
        (region==4'd2 && 32'(global_start[59:48])<32'(CORES) &&
         global_start[45:32]==14'd0 && remote_end<=33'(LOCAL_BYTES));
    assign bad_address=active_ways!=0 && (!in_region ||
        (!whole_line && (misaligned || lookup_end>line_bytes)));
endmodule
