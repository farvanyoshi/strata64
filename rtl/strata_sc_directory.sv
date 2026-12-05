// Four-way interleave of consecutive physical entries. A set may start in
// any bank, including with a three-way runtime configuration.
module strata_sc_directory #(
    parameter integer ENTRY_BITS=11,
    localparam integer ROW_BITS=ENTRY_BITS-2,
    localparam integer ROWS=1 << ROW_BITS
) (
    input wire clk,reset,clear,
    input wire [1:0] query,ways_minus_one,
    input wire [2*ENTRY_BITS-1:0] query_first,
    output wire [511:0] query_backing,
    output wire [23:0] query_flags,
    input wire [ENTRY_BITS-1:0] scan_entry,
    output wire [63:0] scan_backing,
    output wire [2:0] scan_flags,
    output wire any_pinned,any_dirty,
    output wire [(1<<ENTRY_BITS)-1:0] dirty_entries,
    input wire fill,
    input wire [ENTRY_BITS-1:0] fill_entry,
    input wire [63:0] fill_backing,
    input wire [2:0] retire,
    input wire [3*ENTRY_BITS-1:0] retire_entries,
    input wire [5:0] retire_flags,
    input wire [1:0] issue,
    input wire [2*ENTRY_BITS-1:0] issue_entries,
    input wire [5:0] issue_flags
);
    wire [127:0] backing[0:3];
    wire [5:0] flags[0:3];
    wire [63:0] scanned_backing[0:3];
    wire [2:0] scanned_flags[0:3];
    wire [3:0] dirty,pinned;
    assign any_dirty=|dirty;
    assign any_pinned=|pinned;
    assign scan_backing=scanned_backing[scan_entry[1:0]];
    assign scan_flags=scanned_flags[scan_entry[1:0]];

    for(genvar bank=0;bank<4;bank=bank+1)begin:banks
        wire [2*ROW_BITS-1:0] read_rows;
        wire [3*ROW_BITS-1:0] retire_rows;
        wire [2*ROW_BITS-1:0] issue_rows;
        wire [2:0] bank_retire;
        wire [1:0] bank_issue;
        wire [ROWS-1:0] dirty_rows;
        for(genvar row=0;row<ROWS;row=row+1)begin:flush_order
            assign dirty_entries[row*4+bank]=dirty_rows[row];
        end
        for(genvar port=0;port<3;port=port+1)begin:retirement
            wire [ENTRY_BITS-1:0] retiring=retire_entries[port*ENTRY_BITS +:ENTRY_BITS];
            assign retire_rows[port*ROW_BITS +:ROW_BITS]=retiring[ENTRY_BITS-1:2];
            assign bank_retire[port]=retire[port] && retiring[1:0]==2'(bank);
        end
        for(genvar port=0;port<2;port=port+1)begin:ports
            wire [ROW_BITS-1:0] first_row=query_first[port*ENTRY_BITS+2 +:ROW_BITS];
            wire [ENTRY_BITS-1:0] issuing=issue_entries[port*ENTRY_BITS +:ENTRY_BITS];
            if(bank==3)begin:last_bank
                assign read_rows[port*ROW_BITS +:ROW_BITS]=first_row;
            end else begin:crossing_bank
                wire [1:0] first_bank=query_first[port*ENTRY_BITS +:2];
                assign read_rows[port*ROW_BITS +:ROW_BITS]=first_row+ROW_BITS'(first_bank>2'(bank));
            end
            assign issue_rows[port*ROW_BITS +:ROW_BITS]=issuing[ENTRY_BITS-1:2];
            assign bank_issue[port]=issue[port] && issuing[1:0]==2'(bank);
        end
        strata_sc_tag_bank #(.ROW_BITS(ROW_BITS)) directory_bank(
            .clk(clk),.reset(reset),.clear(clear),.read_rows(read_rows),
            .read_backing(backing[bank]),.read_flags(flags[bank]),.any_dirty(dirty[bank]),.any_pinned(pinned[bank]),
            .scan_row(scan_entry[ENTRY_BITS-1:2]),.scan_backing(scanned_backing[bank]),.scan_flags(scanned_flags[bank]),
            .dirty_rows(dirty_rows),
            .fill(fill && fill_entry[1:0]==2'(bank)),.fill_row(fill_entry[ENTRY_BITS-1:2]),.fill_backing(fill_backing),
            .retire(bank_retire),.issue(bank_issue),.retire_rows(retire_rows),.issue_rows(issue_rows),
            .retire_flags(retire_flags),.issue_flags(issue_flags)
        );
    end

    for(genvar port=0;port<2;port=port+1)begin:lookups
        wire [ENTRY_BITS-1:0] first=query_first[port*ENTRY_BITS +:ENTRY_BITS];
        wire [ENTRY_BITS:0] last={1'b0,first}+(ENTRY_BITS+1)'(ways_minus_one);
        for(genvar way=0;way<4;way=way+1)begin:ways
            wire [1:0] bank=first[1:0]+2'(way);
            wire enabled=query[port] && !last[ENTRY_BITS] && way<=int'(ways_minus_one);
            assign query_backing[(port*4+way)*64 +:64]=enabled ? backing[bank][port*64 +:64] : 64'b0;
            assign query_flags[(port*4+way)*3 +:3]=enabled ? flags[bank][port*3 +:3] : 3'b0;
        end
    end
endmodule
