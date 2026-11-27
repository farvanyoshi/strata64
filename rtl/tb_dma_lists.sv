module tb_dma_lists;
    reg clk=0,reset=1;
    reg [1:0] allocate=0,payload_leases=0,live=0,pending=0,payload_writes=0;
    reg command_list=1;
    reg [63:0] command_base,command_bytes,command_rows,command_width;
    reg current_tag=0,next_tag=0,next_pending=0;
    reg [255:0] generations=0;
    reg [11:0] committed_bytes=0;
    reg read_ready=0;
    reg [63:0] read_data=0;
    reg ack=0,ack_tag=0;
    reg [127:0] ack_generation=0;
    reg [63:0] ack_index=0;
    wire ack_accept,read_next,offer_valid,offer_tag,offer_bad;
    wire [63:0] read_address,offer_index,offer_address,scatter_address;
    wire [127:0] offer_generation,descriptor_bases,descriptor_sizes,completed_blocks;
    wire [1:0] listed,descriptor_leases;
    wire gather_done,gather_bad,scatter_bad;
    wire [5:0] scatter_chunk,next_scatter_chunk;
    strata_dma_lists dut(.*);

    always @(posedge clk)begin
        read_ready<=read_next;
        case(read_address)
            64'd8:read_data<=64'd13;
            64'd16:read_data<=64'd1<<61;
            64'd24:read_data<=(64'd1<<60)+64'd3;
            64'd64:read_data<=64'd33;
            64'd72:read_data<=64'd33;
            default:read_data<='x;
        endcase
    end
    task tick;begin #1;clk=1;#1;clk=0;#1;end endtask
    task automatic verify_offer(input bit tag,input [63:0] index,address,input bit bad);
        if(!offer_valid || offer_tag!==tag || offer_index!==index ||
           offer_address!==address || offer_bad!==bad || offer_generation!==generations[tag*128 +:128])
            $fatal(1,"unexpected descriptor for tag %0d index %0d",tag,index);
    endtask
    initial begin
        tick();reset=0;
        allocate=1;command_base=8;command_bytes=24;command_rows=3;command_width=4;
        next_pending=1;tick();
        allocate=0;pending=1;live=1;payload_leases=1;payload_writes=1;generations[127:0]=1;#1;
        verify_offer(0,0,13,0);
        if(descriptor_leases!=1 || descriptor_bases[63:0]!=8 || descriptor_sizes[63:0]!=24)
            $fatal(1,"missing descriptor lease");
        ack=1;ack_generation=2;#1;
        if(ack_accept)$fatal(1,"stale generation acknowledged");
        tick();verify_offer(0,0,13,0);
        ack_generation=1;ack_index=1;#1;
        if(ack_accept)$fatal(1,"wrong descriptor index accepted");
        ack_index=0;#1;
        if(!ack_accept || gather_done)$fatal(1,"first descriptor did not advance");
        tick();ack=0;#1;verify_offer(0,1,64'd1<<61,1);
        if(!gather_bad)$fatal(1,"invalid target not signaled");

        allocate=2;command_base=64;command_bytes=16;command_rows=2;command_width=35;
        ack=1;ack_index=1;tick();
        allocate=0;ack=0;pending=3;live=3;payload_leases=3;generations[255:128]=4;#1;
        verify_offer(0,2,(64'd1<<60)+64'd3,0);
        ack=1;ack_index=2;#1;
        if(!ack_accept || !gather_done || !gather_bad)$fatal(1,"last descriptor did not preserve preceding error");
        next_tag=1;tick();
        ack=0;pending=2;payload_leases=2;live=2;current_tag=1;#1;
        verify_offer(1,0,33,0);
        if(scatter_chunk!=32 || scatter_address!=33 || completed_blocks!=0)$fatal(1,"first scatter boundary");
        committed_bytes[11:6]=32;#1;
        if(next_scatter_chunk!=3 || read_address!=64)$fatal(1,"tail descriptor did not stay in place");
        tick();committed_bytes=0;#1;
        if(scatter_chunk!=3 || scatter_address!=65 || completed_blocks!=0)$fatal(1,"partial block reported complete");
        committed_bytes[11:6]=3;#1;
        if(next_scatter_chunk!=32 || read_address!=72)$fatal(1,"next block was not prefetched");
        tick();committed_bytes=0;#1;
        verify_offer(1,1,33,0);
        if(scatter_bad || scatter_address!=33 || completed_blocks[127:64]!=1)
            $fatal(1,"duplicate target or completed block changed order");
        $display("PASS: two DMA descriptor slots with checked acknowledgment and ordered block handoff");
        $finish;
    end
endmodule
