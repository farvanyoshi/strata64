// Route an aligned ingress slice into the sixteen instruction SRAM banks.
// The caller owns the inactive-region proof and all execute permissions.
module strata_ifetch_split #(
    parameter integer CODE_WORDS=32768,
    localparam integer ROW_BITS=$clog2(CODE_WORDS/16)
) (
    input wire valid,
    input wire [63:0] address,
    input wire [5:0] count,
    input wire [255:0] data,
    output wire [15:0] write_valid,
    output wire [16*ROW_BITS-1:0] write_row,
    output wire [511:0] write_word
);
    wire [64:0] end_address={1'b0,address}+65'(count);
    wire legal=valid && address[1:0]==0 && count[1:0]==0 &&
        count!=0 && count<=6'd32 && end_address<=65'(4*CODE_WORDS);
    wire [3:0] first_bank=address[5:2];
    wire [ROW_BITS-1:0] first_row=address[6 +:ROW_BITS];
    for(genvar bank=0;bank<16;bank=bank+1)begin:banks
        wire [4:0] distance=5'(bank)-{1'b0,first_bank};
        wire [3:0] index=distance[3:0];
        assign write_valid[bank]=legal && index<count[5:2];
        assign write_row[bank*ROW_BITS +:ROW_BITS]=first_row+ROW_BITS'(distance[4]);
        assign write_word[bank*32 +:32]=write_valid[bank] ?
            data[{index[2:0],5'b0} +:32] : 32'b0;
    end
endmodule
