// Exact bfloat16 two-product dot plus one binary32 accumulator.
// All three finite terms share the quantum 2^-266 before any rounding.
module strata_bf16_dot (
    input wire clk, enable,
    input wire [15:0] a0,b0,a1,b1,
    input wire [31:0] accumulator,
    output reg [31:0] result
);
    localparam integer EXPONENT=8, FRACTION=23, BIAS=127, WIDTH=32;
    `include "strata_ieee_layout.svh"
    `define STRATA_IEEE_FN(name) dot_``name
    `include "strata_ieee_math.svh"
    `undef STRATA_IEEE_FN
    localparam integer EXACT_WIDTH=524;

    function automatic [7:0] bf_significand(input [14:0] value);
        bf_significand={|value[14:7],value[6:0]};
    endfunction

    function automatic [EXACT_WIDTH-1:0] product_integer(input [15:0] a,b);
        reg [15:0] mantissa;
        integer shift;
        begin
            mantissa=bf_significand(a[14:0])*bf_significand(b[14:0]);
            // Each effective exponent contributes (exponent - 134).
            shift=(a[14:7]==0 ? 1 : int'({1'b0,a[14:7]}))+
                  (b[14:7]==0 ? 1 : int'({1'b0,b[14:7]}))-2;
            product_integer=EXACT_WIDTH'(mantissa)<<shift;
            if(a[15]^b[15])product_integer=-product_integer;
        end
    endfunction

    wire [23:0] acc_significand=dot_significand(accumulator[30:0]);
    wire signed [POWER-1:0] acc_scale=dot_scale(accumulator[30:23]);
    wire [EXACT_WIDTH-1:0] acc_integer=EXACT_WIDTH'(acc_significand)<<(int'(acc_scale)+266);
    wire invalid0=(a0[14:0]==15'h7f80 && b0[14:0]==0) || (b0[14:0]==15'h7f80 && a0[14:0]==0);
    wire invalid1=(a1[14:0]==15'h7f80 && b1[14:0]==0) || (b1[14:0]==15'h7f80 && a1[14:0]==0);
    wire nan=a0[14:0]>15'h7f80 || b0[14:0]>15'h7f80 ||
             a1[14:0]>15'h7f80 || b1[14:0]>15'h7f80 ||
             dot_is_nan(accumulator[30:0]);
    wire inf0=a0[14:0]==15'h7f80 || b0[14:0]==15'h7f80;
    wire inf1=a1[14:0]==15'h7f80 || b1[14:0]==15'h7f80;
    wire inf_acc=accumulator[30:0]==31'h7f800000;
    wire s0=a0[15]^b0[15], s1=a1[15]^b1[15], sa=accumulator[31];
    wire positive_inf=(inf0 && !s0) || (inf1 && !s1) || (inf_acc && !sa);
    wire negative_inf=(inf0 && s0) || (inf1 && s1) || (inf_acc && sa);

    reg [EXACT_WIDTH-1:0] left,right,addend,absolute_sum;
    wire [EXACT_WIDTH-1:0] signed_sum=left+right+addend;
    reg valid1,valid2,negative1,negative2,special1,special2;
    reg [31:0] special_value1,special_value2;

    function automatic [SUM_WIDTH-1:0] compact(input negative,input [EXACT_WIDTH-1:0] integer_sum);
        integer top,index,shift;
        reg [MAGNITUDE-1:0] shrunk;
        begin
            top=0;
            for(index=0;index<EXACT_WIDTH;index=index+1)
                if(integer_sum[index])top=index;
            shift=top>WINDOW_TOP ? top-WINDOW_TOP : 0;
            shrunk=MAGNITUDE'(integer_sum>>shift);
            // Only the rounding stage needs a window. Bits below it can
            // affect ties but can no longer be exposed by cancellation.
            shrunk[0]=shrunk[0] || integer_sum!=(EXACT_WIDTH'(shrunk)<<shift);
            compact={negative,POWER'(shift-266),shrunk};
        end
    endfunction

    always @(posedge clk)begin
        valid1<=enable;valid2<=valid1;
        if(enable)begin
            left<=product_integer(a0,b0);
            right<=product_integer(a1,b1);
            addend<=sa ? -acc_integer : acc_integer;
            negative1<=s0 && s1 && sa;
            special1<=nan || invalid0 || invalid1 || positive_inf || negative_inf;
            special_value1<=nan || invalid0 || invalid1 || (positive_inf && negative_inf) ?
                            QUIET_NAN : {negative_inf,INFINITY_BITS};
        end
        if(valid1)begin
            special2<=special1;
            special_value2<=special_value1;
            negative2<=signed_sum[EXACT_WIDTH-1] || (signed_sum==0 && negative1);
            absolute_sum<=signed_sum[EXACT_WIDTH-1] ? -signed_sum : signed_sum;
        end
        if(valid2)result<=special2 ? special_value2 : dot_round_finite(compact(negative2,absolute_sum));
    end
endmodule
