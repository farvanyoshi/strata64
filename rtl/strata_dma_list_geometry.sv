// The list itself and its packed payload are separately leased in local RAM.
module strata_dma_list_geometry #(
    parameter integer LOCAL_BYTES=524288
) (
    input wire [63:0] list_base,count,payload_base,payload_bytes,
    input wire payload_write,
    output wire [63:0] list_bytes,
    output wire bad,conflict,
    output wire [63:0] bad_address
);
    wire active=payload_bytes!=0;
    wire size_overflow=|count[63:61];
    assign list_bytes=active ? {count[60:0],3'b0} : 64'b0;
    wire [64:0] list_end={1'b0,list_base}+{1'b0,list_bytes};
    wire [64:0] payload_end={1'b0,payload_base}+{1'b0,payload_bytes};
    wire payload_bad=payload_end>65'(LOCAL_BYTES);
    assign bad=active && (payload_bad || size_overflow || list_end>65'(LOCAL_BYTES));
    assign bad_address=payload_bad ? payload_base : list_base;
    assign conflict=active && !bad && payload_write &&
        {1'b0,list_base}<payload_end && {1'b0,payload_base}<list_end;
endmodule
