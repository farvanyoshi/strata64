// Capture physical destinations at issue. The synchronous local-store read
// sampled at c arrives at c+1. All results publish before issue at c+4.
module strata_sc_lookup_pipe (
    input wire clk,reset,advance,
    input wire [1:0] issue,issue_store,issue_dword,issue_hit,issue_pinned,
    input wire [21:0] issue_set,issue_entry,
    input wire [3:0] issue_way,
    input wire [11:0] issue_scalar,
    input wire [7:0] issue_predicate,
    input wire [127:0] issue_address,issue_store_data,local_read_word,
    output wire pending,
    output wire [1:0] retire,retire_hit,retire_scalar_write,retire_predicate_write,retire_store,retire_miss,
    output wire [21:0] retire_set,retire_entry,
    output wire [3:0] retire_way,
    output wire [5:0] retire_flags,
    output wire [11:0] retire_scalar,
    output wire [7:0] retire_predicate,retire_store_bytes,
    output wire [127:0] retire_address,retire_value
);
    wire [1:0] future;
    assign pending=|future;
    for(genvar lane=0;lane<2;lane=lane+1)begin:lanes
        reg [3:0] valid,store,dword,hit,pinned;
        reg [10:0] sets[0:3],entries[0:3];
        reg [1:0] ways[0:3];
        reg [5:0] scalar[0:3];
        reg [3:0] predicate[0:3];
        reg [63:0] address[0:3],value[0:3];
        reg [63:0] forward_mask,forward_word;
        wire [1:0] same_word;
        for(genvar writer=0;writer<2;writer=writer+1)begin:store_bypass
            assign same_word[writer]=retire_store[writer] &&
                retire_address[writer*64+3 +:61]==issue_address[lane*64+3 +:61];
        end
        wire forward_full=(same_word[0] ? retire_store_bytes[3:0] : retire_store_bytes[7:4])==4'd8;
        wire forward_high=same_word[0] ? retire_address[2] : retire_address[66];
        wire [63:0] forward_value=same_word[0] ? retire_value[63:0] : retire_value[127:64];
        wire [63:0] read_word=(local_read_word[lane*64 +:64] & ~forward_mask) |
            (forward_word & forward_mask);
        wire [63:0] raw=read_word >> {address[0][2:0],3'b0};
        assign future[lane]=|valid[2:0];
        assign retire[lane]=!reset && advance && valid[3];
        assign retire_hit[lane]=retire[lane] && hit[3];
        assign retire_store[lane]=retire_hit[lane] && store[3];
        assign retire_scalar_write[lane]=retire_hit[lane] && !store[3] && scalar[3]!=0;
        assign retire_predicate_write[lane]=retire[lane] && predicate[3]!=0;
        assign retire_miss[lane]=retire[lane] && !hit[3];
        assign retire_set[lane*11 +:11]=sets[3];
        assign retire_entry[lane*11 +:11]=entries[3];
        assign retire_way[lane*2 +:2]=ways[3];
        assign retire_flags[lane*3 +:3]={pinned[3],2'b11};
        assign retire_scalar[lane*6 +:6]=scalar[3];
        assign retire_predicate[lane*4 +:4]=predicate[3];
        assign retire_store_bytes[lane*4 +:4]=dword[3] ? 4'd8 : 4'd4;
        assign retire_address[lane*64 +:64]=address[3];
        assign retire_value[lane*64 +:64]=value[3];

        always @(posedge clk)begin
            if(reset)valid<=0;
            else if(advance)begin
                valid<={valid[2:0],issue[lane]};
                store<={store[2:0],issue_store[lane]};
                dword<={dword[2:0],issue_dword[lane]};
                hit<={hit[2:0],issue_hit[lane]};
                pinned<={pinned[2:0],issue_pinned[lane]};
                if(issue[lane])begin
                    sets[0]<=issue_set[lane*11 +:11];
                    entries[0]<=issue_entry[lane*11 +:11];
                    ways[0]<=issue_way[lane*2 +:2];
                    scalar[0]<=issue_scalar[lane*6 +:6];
                    predicate[0]<=issue_predicate[lane*4 +:4];
                    address[0]<=issue_address[lane*64 +:64];
                    value[0]<=issue_dword[lane] ? issue_store_data[lane*64 +:64] :
                        {32'b0,issue_store_data[lane*64 +:32]};
                    // On the earliest legal reuse, the physical SRAM may
                    // return old bytes while the retiring store writes.
                    forward_mask<=same_word==0 ? 64'b0 : forward_full ? ~64'b0 :
                        forward_high ? 64'hffff_ffff_0000_0000 : 64'h0000_0000_ffff_ffff;
                    forward_word<=forward_high ? forward_value<<32 : forward_value;
                end
                if(valid[0])
                    value[1]<=store[0] ? value[0] : dword[0] ? raw : {32'b0,raw[31:0]};
                if(valid[1])value[2]<=value[1];
                if(valid[2])value[3]<=value[2];
                for(integer stage=0;stage<3;stage=stage+1)if(valid[stage])begin
                    sets[stage+1]<=sets[stage];entries[stage+1]<=entries[stage];
                    ways[stage+1]<=ways[stage];scalar[stage+1]<=scalar[stage];
                    predicate[stage+1]<=predicate[stage];address[stage+1]<=address[stage];
                end
            end
        end
    end
endmodule
