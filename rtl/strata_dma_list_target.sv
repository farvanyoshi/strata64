// Check the full block, including the tail following its last DMA beat.
module strata_dma_list_target (
    input wire [63:0] address,block_bytes,
    output wire valid
);
    wire [64:0] end_offset={5'b0,address[59:0]}+{1'b0,block_bytes};
    assign valid=(address[63:60]==0 && end_offset<=65'd1073741824) ||
        (address[63:60]==1 && end_offset<=65'd33554432);
endmodule
