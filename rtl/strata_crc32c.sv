// One compute stage followed by writeback at issue + 2.
module strata_crc32c (
    input wire clk, enable,
    input wire [31:0] state,
    input wire [63:0] data,
    output reg [31:0] result
);
    // CRC is linear over GF(2). Generate a constant dot product per result
    // bit, so the runtime datapath uses parallel XOR reductions.
    function automatic [31:0] remainder(input [63:0] word);
        integer step;
        reg [63:0] work;
        begin
            work=word;
            for(step=0;step<64;step=step+1)
                work=(work>>1) ^ (work[0] ? 64'h82f63b78 : 64'b0);
            remainder=work[31:0];
        end
    endfunction

    function automatic [63:0] coefficients(input [4:0] output_bit);
        integer bit_index;
        reg [31:0] basis;
        begin
            for(bit_index=0;bit_index<64;bit_index=bit_index+1)begin
                basis=remainder(64'b1<<bit_index);
                coefficients[bit_index]=basis[output_bit];
            end
        end
    endfunction

    wire [63:0] mixed=data ^ {32'b0,state};
    wire [31:0] next_result;
    for(genvar bit_index=0;bit_index<32;bit_index=bit_index+1)begin:parity
        localparam [63:0] COEFFICIENTS=coefficients(5'(bit_index));
        assign next_result[bit_index]=^(mixed & COEFFICIENTS);
    end

    always @(posedge clk) if(enable)result<=next_result;
endmodule
