// Q2.62 lower-bound polynomial with a source-bound full-domain rounding audit.
// Every accepted input produces a result for writeback at issue + 6.
module strata_f32_exp2 (
    input wire clk, enable,
    input wire [31:0] operand,
    output reg [31:0] result
);
    `include "strata_exp2_constants.svh"
    `include "strata_f32_approx_round.svh"
    localparam [63:0] ONE=64'h4000000000000000;
    wire [30:0] magnitude=operand[30:0];
    wire negative=operand[31];
    wire overflow=!negative && magnitude>=31'h43000000;
    wire underflow=negative && magnitude>=31'h43160000;
    wire near_one=magnitude<=31'h32800000;
    wire nan=magnitude>31'h7f800000;
    wire trivial=nan || overflow || underflow || near_one;
    wire [31:0] special=nan ? 32'h7fc00000 : overflow ? 32'h7f800000 :
                       underflow ? 32'b0 : 32'h3f800000;

    wire signed [31:0] shift=150-int'({1'b0,operand[30:23]});
    wire [23:0] mantissa={|operand[30:23],operand[22:0]};
    wire [9:0] whole=10'(mantissa>>shift);
    wire [63:0] remainder=64'(mantissa) & ((64'b1<<shift)-1);
    wire [63:0] fraction_abs=remainder<<(62-shift);
    wire [63:0] fraction=negative && remainder!=0 ? ONE-fraction_abs : fraction_abs;
    wire unused_fraction_high=&{1'b0,fraction[63:62]};
    wire signed [9:0] floor_x=negative ? 10'sd0-$signed(whole)-10'(remainder!=0) : $signed(whole);
    wire [63:0] residual={10'b0,fraction[53:0]};

    function automatic [63:0] qmul(input [63:0] a,b);
        reg [127:0] product;
        begin
            product=a*b;
            qmul=64'(product>>62);
        end
    endfunction

    function automatic [63:0] step(input [63:0] term, argument, input [2:0] index);
        step=exp2_coefficient(index)+qmul(term,argument);
    endfunction

    reg [3:0] valid,exceptional;
    reg [63:0] polynomial [0:3], bases [0:3], rest [0:2];
    reg signed [9:0] floors [0:3];
    reg [31:0] specials [0:3];
    integer stage;
    always @(posedge clk)begin
        valid<={valid[2:0],enable};
        exceptional<={exceptional[2:0],trivial};
        if(enable)begin
            polynomial[0]<=step(exp2_coefficient(7),residual,6);
            bases[0]<=exp2_factor(fraction[61:54]);
            rest[0]<=residual;
            floors[0]<=floor_x;
            specials[0]<=special;
        end
        if(valid[0])polynomial[1]<=step(step(polynomial[0],rest[0],5),rest[0],4);
        if(valid[1])polynomial[2]<=step(step(polynomial[1],rest[1],3),rest[1],2);
        if(valid[2])polynomial[3]<=step(step(polynomial[2],rest[2],1),rest[2],0);
        for(stage=1;stage<4;stage=stage+1)
            if(valid[stage-1])begin
                bases[stage]<=bases[stage-1];
                floors[stage]<=floors[stage-1];
                specials[stage]<=specials[stage-1];
                if(stage<3)rest[stage]<=rest[stage-1];
            end
    end

    function automatic [31:0] pack(input [63:0] q, input signed [9:0] exponent);
        integer cut;
        reg [63:0] remainder_bits,half;
        reg [24:0] digits,rounded;
        begin
            cut=exponent< -126 ? 62-149-int'(exponent) : 62-23;
            digits=25'(q>>cut);
            half=64'b1<<(cut-1);
            remainder_bits=q&((half<<1)-1);
            rounded=25'(digits)+25'(remainder_bits>half || (remainder_bits==half && digits[0]));
            pack=exponent< -126 ? 32'(rounded) :
                 32'((int'(exponent)+126)<<23)+32'(rounded);
        end
    endfunction

    wire [31:0] raw=exceptional[3] ? specials[3] : pack(qmul(bases[3],polynomial[3]),floors[3]);
    always @(posedge clk)if(valid[3])result<=quantize_approximation(raw);
endmodule
