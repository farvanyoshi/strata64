// Global copy uses no local lease. Both complete external intervals are
// checked at issue. Overlap requires a snapshot at the first fabric beat.
module strata_dma_copy_geometry (
    input wire [63:0] source,destination,bytes,
    output wire bad_size,bad_address,snapshot,
    output wire [63:0] fault_address
);
    wire source_ok,destination_ok;
    strata_dma_list_target source_range(.address(source),.block_bytes(bytes),.valid(source_ok));
    strata_dma_list_target destination_range(.address(destination),.block_bytes(bytes),.valid(destination_ok));
    assign bad_size=bytes>64'd16777216;
    assign bad_address=bytes!=0 && !bad_size && (!source_ok || !destination_ok);
    assign fault_address=!source_ok ? source : destination;
    wire [64:0] source_end={1'b0,source}+{1'b0,bytes};
    wire [64:0] destination_end={1'b0,destination}+{1'b0,bytes};
    assign snapshot=bytes!=0 && !bad_size && source_ok && destination_ok &&
        {1'b0,source}<destination_end && {1'b0,destination}<source_end;
endmodule
