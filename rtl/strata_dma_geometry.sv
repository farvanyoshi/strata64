// Reference DRAM/shared geometry for a packed inbound rectangle. One row
// with a zero stride describes a linear transfer.
module strata_dma_geometry #(
    parameter integer LOCAL_BYTES=524288
) (
    input wire [63:0] source,destination,rows,row_bytes,stride,
    output wire [63:0] total,
    output wire bad_size,bad_address,
    output wire [63:0] fault_address
);
    localparam [63:0] LIMIT=64'd16777216;
    wire empty=rows==0 || row_bytes==0;

    // For nonempty legal shapes both factors are at most the transfer limit.
    // Check that before using the bounded products for endpoints.
    wire [49:0] packed_bytes=rows[24:0]*row_bytes[24:0];
    assign bad_size=!empty && (rows>LIMIT || row_bytes>LIMIT || packed_bytes>50'(LIMIT));
    assign total=empty ? 64'b0 : {14'b0,packed_bytes};

    wire [24:0] preceding_rows=rows[24:0]-25'd1;
    wire signed [89:0] displacement=$signed({1'b0,preceding_rows})*$signed(stride);
    wire signed [89:0] last=$signed({26'b0,source})+displacement;
    wire [63:0] last_raw=last[63:0];
    wire last_in_word=last[89:64]==0;
    wire [63:0] first=source<last_raw ? source : last_raw;
    wire [63:0] highest=source<last_raw ? last_raw : source;
    wire [64:0] extent={1'b0,highest}-{1'b0,first}+{1'b0,row_bytes};
    wire [64:0] source_end={5'b0,first[59:0]}+extent;
    wire source_ok=(first[63:60]==0 && source_end<=65'd1073741824) ||
                   (first[63:60]==1 && source_end<=65'd33554432);
    wire [64:0] destination_end={1'b0,destination}+{1'b0,total};
    wire destination_ok=destination_end<=65'(LOCAL_BYTES);
    assign bad_address=!empty && !bad_size && (!last_in_word || extent[64] || !source_ok || !destination_ok);
    assign fault_address=(!last_in_word || extent[64]) ? source : !source_ok ? first : destination;
endmodule
