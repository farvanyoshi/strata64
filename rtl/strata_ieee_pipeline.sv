// Binary arithmetic with input_a single rounding, including for fused products.
// Results are ready for input_a writeback at issue + 4.
module strata_ieee_pipeline #(
    parameter integer EXPONENT=11,
    parameter integer FRACTION=52,
    parameter integer BIAS=(1<<(EXPONENT-1))-1,
    parameter integer WIDTH=1+EXPONENT+FRACTION
)(
    input wire clk,enable,
    input wire [1:0] opcode,
    input wire [WIDTH-1:0] input_a,input_b,input_c,
    output reg [WIDTH-1:0] result
);
    `include "strata_ieee_layout.svh"
    `define STRATA_IEEE_FN(name) pipe_``name
    `include "strata_ieee_math.svh"
    `undef STRATA_IEEE_FN

    wire multiply=opcode[1], fused=opcode==3, subtract=opcode==1;
    wire [SIGNIFICAND-1:0] a_sig=pipe_significand(input_a[WIDTH-2:0]);
    wire [SIGNIFICAND-1:0] b_sig=pipe_significand(input_b[WIDTH-2:0]);
    wire [SIGNIFICAND-1:0] c_sig=pipe_significand(input_c[WIDTH-2:0]);
    wire a_inf=input_a[WIDTH-2:0]==INFINITY_BITS, b_inf=input_b[WIDTH-2:0]==INFINITY_BITS;
    wire c_inf=input_c[WIDTH-2:0]==INFINITY_BITS;
    wire nan=pipe_is_nan(input_a[WIDTH-2:0]) || pipe_is_nan(input_b[WIDTH-2:0]) ||
             (fused && pipe_is_nan(input_c[WIDTH-2:0]));
    wire invalid_product=multiply && ((a_inf && b_sig==0) || (b_inf && a_sig==0));
    wire left_inf=multiply ? a_inf || b_inf : a_inf;
    wire right_inf=fused ? c_inf : !multiply && b_inf;
    wire left_sign=input_a[WIDTH-1] ^ (multiply && input_b[WIDTH-1]);
    wire right_sign=fused ? input_c[WIDTH-1] : multiply ? left_sign : input_b[WIDTH-1]^subtract;
    wire invalid_sum=left_inf && right_inf && left_sign!=right_sign;

    reg valid1,valid2,special1,special2;
    reg [WIDTH-1:0] special_value1,special_value2;
    reg [PRODUCT_WIDTH-1:0] left,right;
    reg signed [POWER-1:0] left_scale,right_scale;
    reg left_negative,right_negative;
    reg [SUM_WIDTH-1:0] finite;
    always @(posedge clk)begin
        valid1<=enable; valid2<=valid1;
        if(enable)begin
            special1<=nan || invalid_product || left_inf || right_inf;
            special_value1<=nan || invalid_product || invalid_sum ? QUIET_NAN :
                            {left_inf ? left_sign : right_sign,INFINITY_BITS};
            left<=multiply ? a_sig*b_sig : PRODUCT_WIDTH'(a_sig);
            right<=fused ? PRODUCT_WIDTH'(c_sig) : multiply ? PRODUCT_WIDTH'(0) : PRODUCT_WIDTH'(b_sig);
            left_scale<=pipe_scale(input_a[WIDTH-2:FRACTION])+
                         (multiply ? pipe_scale(input_b[WIDTH-2:FRACTION]) : POWER'(0));
            right_scale<=pipe_scale(fused ? input_c[WIDTH-2:FRACTION] : input_b[WIDTH-2:FRACTION]);
            left_negative<=left_sign;
            right_negative<=right_sign;
        end
        if(valid1)begin
            special2<=special1;
            special_value2<=special_value1;
            finite<=pipe_combine(left,right,left_scale,right_scale,left_negative,right_negative);
        end
        if(valid2)result<=special2 ? special_value2 : pipe_round_finite(finite);
    end
endmodule
