// One of four interleaved directory banks. Two lookup ports and one
// maintenance port observe retiring metadata before current issue writes.
// Two lookup retirements and one confirmed writeback can update flags.
// Only fills replace the backing address.
module strata_sc_tag_bank #(
    parameter integer ROW_BITS=9,
    localparam integer ROWS=1 << ROW_BITS
) (
    input wire clk,reset,clear,
    input wire [2*ROW_BITS-1:0] read_rows,
    output wire [127:0] read_backing,
    output wire [5:0] read_flags, // each port: {pinned,dirty,valid}
    input wire [ROW_BITS-1:0] scan_row,
    output wire [63:0] scan_backing,
    output wire [2:0] scan_flags,
    output wire any_pinned,any_dirty,
    output wire [ROWS-1:0] dirty_rows,
    input wire fill,
    input wire [ROW_BITS-1:0] fill_row,
    input wire [63:0] fill_backing,
    input wire [2:0] retire,
    input wire [3*ROW_BITS-1:0] retire_rows,
    input wire [5:0] retire_flags,
    input wire [1:0] issue,
    input wire [2*ROW_BITS-1:0] issue_rows,
    input wire [5:0] issue_flags
);
    reg [63:0] backing[0:ROWS-1];
    reg [ROWS-1:0] valid,dirty,pinned;
    reg [ROWS-1:0] visible_valid,visible_dirty,visible_pinned;
    reg [ROWS-1:0] next_valid,next_dirty,next_pinned;
    always @* begin
        visible_valid=valid;
        visible_dirty=dirty;
        visible_pinned=pinned;
        if(fill)begin
            visible_valid[fill_row]=1;
            visible_dirty[fill_row]=0;
            visible_pinned[fill_row]=0;
        end
        for(integer port=0;port<2;port=port+1)begin
            if(retire[port])begin
                visible_valid[retire_rows[port*ROW_BITS +:ROW_BITS]]=retire_flags[port*3];
                visible_dirty[retire_rows[port*ROW_BITS +:ROW_BITS]]=retire_flags[port*3 +1];
                visible_pinned[retire_rows[port*ROW_BITS +:ROW_BITS]]=retire_flags[port*3 +2];
            end
        end
        // Confirmation clears dirty while preserving the tag and pin.
        if(retire[2])visible_dirty[retire_rows[2*ROW_BITS +:ROW_BITS]]=0;
    end
    always @* begin
        next_valid=visible_valid;
        next_dirty=visible_dirty;
        next_pinned=visible_pinned;
        for(integer port=0;port<2;port=port+1)begin
            if(issue[port])begin
                next_valid[issue_rows[port*ROW_BITS +:ROW_BITS]]=issue_flags[port*3];
                next_dirty[issue_rows[port*ROW_BITS +:ROW_BITS]]=issue_flags[port*3 +1];
                next_pinned[issue_rows[port*ROW_BITS +:ROW_BITS]]=issue_flags[port*3 +2];
            end
        end
    end
    assign dirty_rows=visible_dirty & visible_valid;
    assign any_dirty=|dirty_rows;
    assign any_pinned=|(visible_pinned & visible_valid);
    for(genvar reader=0;reader<2;reader=reader+1)begin:read_ports
        wire [ROW_BITS-1:0] row=read_rows[reader*ROW_BITS +:ROW_BITS];
        wire live=visible_valid[row];
        assign read_flags[reader*3 +:3]=live ? {visible_pinned[row],visible_dirty[row],1'b1} : 3'b0;
        assign read_backing[reader*64 +:64]=live ?
            (fill && row==fill_row ? fill_backing : backing[row]) : 64'b0;
    end
    // Maintenance read-ahead can depend on accepted issue; keep its
    // address and outputs separate from the admission-time query ports.
    wire scan_live=visible_valid[scan_row];
    assign scan_backing=scan_live ?
        (fill && scan_row==fill_row ? fill_backing : backing[scan_row]) : 64'b0;
    assign scan_flags=scan_live ? {visible_pinned[scan_row],visible_dirty[scan_row],1'b1} : 3'b0;

    always @(posedge clk)begin
        if(reset || clear)begin
            valid<=0;dirty<=0;pinned<=0;
        end else begin
            valid<=next_valid;dirty<=next_dirty;pinned<=next_pinned;
            if(fill)backing[fill_row]<=fill_backing;
        end
    end
endmodule
