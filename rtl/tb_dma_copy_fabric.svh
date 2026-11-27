// Independent test peer for global copy. Use the sparse fabric memory, not
// either reference engine's results, to compute actual writes.
localparam integer COPY_FIXTURE_BYTES=2048;
reg [63:0] copy_base[0:1],copy_length[0:1];
reg [127:0] copy_generation[0:1];
reg copy_needs_snapshot[0:1];
reg [7:0] copy_snapshot_data[0:1][0:COPY_FIXTURE_BYTES-1];

function automatic [7:0] fabric_byte(input [63:0] address);
    integer slot;
    begin
        slot=fabric_find({address[63:3],3'b0});
        fabric_byte=slot<0 ? 8'b0 : fabric_value[slot][{address[2:0],3'b0} +:8];
    end
endfunction

task automatic fabric_store_byte(input [63:0] address,input [7:0] value);
    integer slot;
    reg [63:0] word_address,next_word;
    begin
        word_address={address[63:3],3'b0};
        slot=fabric_find(word_address);
        next_word=slot<0 ? 64'b0 : fabric_value[slot];
        next_word[{address[2:0],3'b0} +:8]=value;
        fabric_store(word_address,next_word);
    end
endtask

task automatic dma_peer_launch;
    begin
        copy_base[dma_request_tag]=dma_source;
        copy_length[dma_request_tag]=dma_bytes;
        copy_generation[dma_request_tag]=dma_generation;
        copy_needs_snapshot[dma_request_tag]=dma_copy_snapshot;
    end
endtask

task automatic dma_peer_write(output reg [255:0] beat);
    begin
        beat=dma_offer_data;
        if(dma_offer_copy)begin
            if(dma_offer_generation!==copy_generation[dma_offer_tag] ||
               dma_offer_source!==copy_base[dma_offer_tag]+dma_offer_offset)
                $fatal(1,"global copy beat disagrees with issued request");
            if(copy_needs_snapshot[dma_offer_tag] && dma_offer_offset==0)begin
                if(copy_length[dma_offer_tag]>64'(COPY_FIXTURE_BYTES))
                    $fatal(1,"fixture overlap exceeds test fabric snapshot capacity");
                for(integer index=0;index<int'(copy_length[dma_offer_tag]);index=index+1)
                    copy_snapshot_data[dma_offer_tag][index]=fabric_byte(dma_offer_source+64'(index));
            end
            beat=0;
            for(integer index=0;index<int'(dma_commit_bytes);index=index+1)
                beat[8*index +:8]=copy_needs_snapshot[dma_offer_tag] ?
                    copy_snapshot_data[dma_offer_tag][int'(dma_offer_offset)+index] :
                    fabric_byte(dma_offer_source+64'(index));
        end
        for(integer index=0;index<int'(dma_commit_bytes);index=index+1)
            fabric_store_byte(dma_offer_address+64'(index),beat[8*index +:8]);
    end
endtask
