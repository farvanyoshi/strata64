// Eight lanes are reduced by adjacent pairs. One rounded operation per
// node preserves the required tree even for cancellation and NaNs.
module strata_f32_reduce (
    input wire clk, enable, maximum,
    input wire [255:0] operands,
    output reg [31:0] result
);
    `define STRATA_F32_FN(name) reduce_``name
    `include "strata_f32_order.svh"
    `undef STRATA_F32_FN
    `include "strata_f32_round.svh"

    function automatic [31:0] f32_add(input [31:0] a,b);
        reg [47:0] mantissa_a,mantissa_b;
        reg [5:0] lead_a,lead_b;
        reg signed [10:0] top_a,top_b,top;
        reg [55:0] left,right,magnitude;
        reg sign_bit;
        begin
            if(reduce_f32_nan(a[30:0]) || reduce_f32_nan(b[30:0]) ||
               (a[30:0]==31'h7f800000 && b[30:0]==31'h7f800000 && a[31]!=b[31]))
                f32_add=32'h7fc00000;
            else if(a[30:0]==31'h7f800000)f32_add=a;
            else if(b[30:0]==31'h7f800000)f32_add=b;
            else begin
                mantissa_a={24'b0,a[30:23]!=0,a[22:0]};
                mantissa_b={24'b0,b[30:23]!=0,b[22:0]};
                lead_a=leading48(mantissa_a); lead_b=leading48(mantissa_b);
                top_a=scale(a[30:23])+$signed({5'b0,lead_a});
                top_b=scale(b[30:23])+$signed({5'b0,lead_b});
                top=mantissa_b==0 || (mantissa_a!=0 && top_a>=top_b) ? top_a : top_b;
                left=mantissa_a==0 ? 56'b0 : align(mantissa_a,lead_a,top-top_a);
                right=mantissa_b==0 ? 56'b0 : align(mantissa_b,lead_b,top-top_b);
                if(a[31]==b[31])begin
                    magnitude=left+right;
                    sign_bit=a[31];
                end else if(left>=right)begin
                    magnitude=left-right;
                    sign_bit=a[31] && left!=right;
                end else begin
                    magnitude=right-left;
                    sign_bit=b[31];
                end
                f32_add=pack(sign_bit,magnitude,top-11'sd54);
            end
        end
    endfunction

    reg [31:0] first [0:3], second [0:1];
    reg [1:0] valid,is_maximum;
    integer i;
    always @(posedge clk)begin
        valid<={valid[0],enable};
        is_maximum<={is_maximum[0],maximum};
        if(enable)
            for(i=0;i<4;i=i+1)
                first[i]<=maximum ? reduce_f32_minmax(operands[64*i +:32],operands[64*i+32 +:32],0) :
                                    f32_add(operands[64*i +:32],operands[64*i+32 +:32]);
        if(valid[0])
            for(i=0;i<2;i=i+1)
                second[i]<=is_maximum[0] ? reduce_f32_minmax(first[2*i],first[2*i+1],0) :
                                           f32_add(first[2*i],first[2*i+1]);
        if(valid[1])result<=is_maximum[1] ? reduce_f32_minmax(second[0],second[1],0) :
                                           f32_add(second[0],second[1]);
    end
endmodule
