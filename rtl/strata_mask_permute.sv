// Stable bit extraction and deposit via a binary tree of mask counts.
// Gathering joins the two packed children. Depositing sends the low packed
// bits left and shifts the remaining bits to the right child.
module strata_mask_permute (
    input wire [63:0] source, mask,
    output wire [63:0] extracted, deposited
);
    wire [6:0] count [1:127];
    wire [63:0] gathered [1:127], distributed [1:127];
    assign distributed[1]=source;
    assign extracted=gathered[1];
    for(genvar depth=0;depth<6;depth=depth+1)begin:levels
        localparam integer BLOCKS=1<<depth;
        localparam integer WIDTH=64>>depth, HALF=WIDTH/2;
        for(genvar block=0;block<BLOCKS;block=block+1)begin:nodes
            localparam integer NODE=BLOCKS+block, LEFT=2*NODE, RIGHT=LEFT+1;
            wire [WIDTH-1:0] packed_right=WIDTH'(gathered[RIGHT]) << count[LEFT];
            wire [HALF-1:0] shifted_down=HALF'(distributed[NODE] >> count[LEFT]);
            assign count[NODE]=count[LEFT]+count[RIGHT];
            assign gathered[NODE]=gathered[LEFT] | 64'(packed_right);
            assign distributed[LEFT]=64'(distributed[NODE][HALF-1:0]);
            assign distributed[RIGHT]=64'(shifted_down);
        end
    end
    for(genvar bit_index=0;bit_index<64;bit_index=bit_index+1)begin:leaves
        assign count[64+bit_index]={6'b0,mask[bit_index]};
        assign gathered[64+bit_index]={63'b0,source[bit_index]&mask[bit_index]};
        assign deposited[bit_index]=distributed[64+bit_index][0]&mask[bit_index];
    end
endmodule
