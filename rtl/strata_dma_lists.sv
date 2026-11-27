// Descriptor streaming and scatter row limits. The local read path and the
// allocation engine each supply one boundary of lookahead.
module strata_dma_lists (
    input wire clk,reset,
    input wire [1:0] allocate,payload_leases,live,pending,payload_writes,
    input wire command_list,
    input wire [63:0] command_base,command_bytes,command_rows,command_width,
    input wire current_tag,next_tag,next_pending,
    input wire [255:0] generations,
    input wire [11:0] committed_bytes,
    input wire read_ready,
    input wire [63:0] read_data,
    input wire ack,ack_tag,
    input wire [127:0] ack_generation,
    input wire [63:0] ack_index,
    output wire ack_accept,read_next,
    output wire [63:0] read_address,
    output wire offer_valid,offer_tag,offer_bad,
    output wire [127:0] offer_generation,
    output wire [63:0] offer_index,offer_address,
    output reg [1:0] listed,
    output wire [1:0] descriptor_leases,
    output reg [127:0] descriptor_bases,descriptor_sizes,
    output wire gather_done,gather_bad,scatter_bad,
    output wire [5:0] scatter_chunk,next_scatter_chunk,
    output wire [63:0] scatter_address,
    output wire [127:0] completed_blocks
);
    wire [63:0] block[0:1],block_offset[0:1],width[0:1],next_address[0:1];
    wire [5:0] chunk[0:1],next_chunk[0:1];
    wire [1:0] entry_pending,next_entry_pending,invalid_prefix,gather_finished;
    wire next_new=allocate[next_tag];
    wire current_outbound=!payload_writes[current_tag];
    reg fetched_tag;
    wire target_valid;

    assign descriptor_leases=payload_leases & listed;
    assign read_next=next_pending && (next_new ? command_list && command_bytes!=0 :
        listed[next_tag] && next_entry_pending[next_tag]);
    assign read_address=next_new ? command_base : next_address[next_tag];
    assign offer_valid=read_ready && current_tag==fetched_tag && pending[current_tag] &&
        listed[current_tag] && entry_pending[current_tag];
    assign offer_tag=current_tag;
    assign offer_generation=generations[current_tag*128 +:128];
    assign offer_index=block[current_tag];
    assign offer_address=read_data;
    strata_dma_list_target target(.address(read_data),.block_bytes(width[current_tag]),.valid(target_valid));
    assign offer_bad=offer_valid && !target_valid;
    assign ack_accept=offer_valid && !current_outbound &&
        ack && ack_tag==offer_tag && ack_generation==offer_generation && ack_index==offer_index;
    assign gather_done=gather_finished[current_tag];
    assign gather_bad=invalid_prefix[current_tag] || offer_bad;
    assign scatter_bad=offer_bad;
    assign scatter_chunk=chunk[current_tag];
    assign next_scatter_chunk=next_new ? (command_width>64'd32 ? 6'd32 : command_width[5:0]) :
        next_chunk[next_tag];
    assign scatter_address=read_data+block_offset[current_tag];

    for(genvar tag=0;tag<2;tag=tag+1)begin:slots
        wire [63:0] unused_entry_address;
        assign completed_blocks[tag*64 +:64]=live[tag] && listed[tag] && !payload_writes[tag] ?
            block[tag] : 64'b0;
        strata_dma_list_cursor entry_cursor(
            .clk(clk),.reset(reset),.start(allocate[tag]),
            .list_base(command_base),.rows(command_rows),.block_bytes(command_width),
            .accept_entry(ack_accept && current_tag==1'(tag)),.invalid_entry(!target_valid),
            .committed_bytes(committed_bytes[tag*6 +:6]),.block(block[tag]),
            .block_offset(block_offset[tag]),.entry_address(unused_entry_address),
            .next_entry_address(next_address[tag]),.width(width[tag]),
            .entry_pending(entry_pending[tag]),.next_entry_pending(next_entry_pending[tag]),
            .chunk_bytes(chunk[tag]),.next_chunk_bytes(next_chunk[tag]),
            .invalid_prefix(invalid_prefix[tag]),.gather_done(gather_finished[tag])
        );
        always @(posedge clk)
            if(reset)begin
                listed[tag]<=0;
                descriptor_bases[tag*64 +:64]<=0;
                descriptor_sizes[tag*64 +:64]<=0;
            end else if(allocate[tag])begin
                listed[tag]<=command_list;
                descriptor_bases[tag*64 +:64]<=command_base;
                descriptor_sizes[tag*64 +:64]<=command_list ? command_bytes : 64'b0;
            end
    end
    always @(posedge clk)
        if(reset)fetched_tag<=0;
        else if(read_next)fetched_tag<=next_tag;
endmodule
