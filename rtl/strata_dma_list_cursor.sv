// A descriptor cursor counts acknowledged gather entries or fully written
// scatter blocks. The byte cursor inside a scatter block is independent.
module strata_dma_list_cursor (
    input wire clk,reset,start,
    input wire [63:0] list_base,rows,block_bytes,
    input wire accept_entry,invalid_entry,
    input wire [5:0] committed_bytes,
    output reg [63:0] block,block_offset,
    output wire [63:0] entry_address,next_entry_address,width,
    output wire entry_pending,next_entry_pending,
    output wire [5:0] chunk_bytes,next_chunk_bytes,
    output wire invalid_prefix,gather_done
);
    reg [63:0] base,count,row_bytes;
    reg bad;
    assign width=row_bytes;
    assign entry_pending=block<count && row_bytes!=0;
    wire skip=entry_pending && accept_entry;
    wire [63:0] used=block_offset+(entry_pending ? 64'(committed_bytes) : 64'b0);
    wire finish_block=skip || (entry_pending && committed_bytes!=0 && used==row_bytes);
    wire [63:0] next_block=block+64'(finish_block);
    wire [63:0] next_within=finish_block ? 64'b0 : used;
    assign invalid_prefix=bad || (skip && invalid_entry);
    assign gather_done=block+64'(skip)>=count || row_bytes==0;
    assign entry_address=base+(block<<3);
    assign next_entry_address=base+(next_block<<3);
    assign next_entry_pending=next_block<count && row_bytes!=0;
    wire [63:0] remaining=entry_pending ? row_bytes-block_offset : 64'b0;
    wire [63:0] next_remaining=next_entry_pending ? row_bytes-next_within : 64'b0;
    assign chunk_bytes=remaining>64'd32 ? 6'd32 : remaining[5:0];
    assign next_chunk_bytes=next_remaining>64'd32 ? 6'd32 : next_remaining[5:0];

    always @(posedge clk)begin
        if(reset || start)begin
            base<=reset ? 64'b0 : list_base;
            count<=reset ? 64'b0 : rows;
            row_bytes<=reset ? 64'b0 : block_bytes;
            block<=0;block_offset<=0;bad<=0;
        end else begin
            block<=next_block;
            block_offset<=next_within;
            bad<=invalid_prefix;
        end
    end
endmodule
