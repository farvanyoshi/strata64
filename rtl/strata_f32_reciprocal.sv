// Integer midpoint rounding for 1/x and 1/sqrt(x), both ready at issue + 6.
module strata_f32_reciprocal (
    input wire clk, enable, square_root,
    input wire [31:0] operand,
    output reg [31:0] result
);
    `include "strata_f32_approx_round.svh"
    localparam integer PRECISION=80, SELECT_STATE=24+2*PRECISION;
    wire [23:0] significand={|operand[30:23],operand[22:0]};
    wire negative=operand[31];
    wire [30:0] magnitude=operand[30:0];
    wire is_nan=magnitude>31'h7f800000;
    wire is_inf=magnitude==31'h7f800000;
    wire is_zero=magnitude==0;

    function automatic integer leading(input [23:0] bits);
        integer i;
        begin
            leading=0;
            for(i=0;i<24;i=i+1)
                if(bits[i])leading=i;
        end
    endfunction

    wire exact_power=(significand & (significand-1))==0;
    wire signed [31:0] quantum=(operand[30:23]==0 ? 32'sd1 : int'({1'b0,operand[30:23]}))-150;
    wire signed [31:0] exponent_x=quantum+leading(significand);
    wire signed [31:0] exponent_rcp=-exponent_x-int'(!exact_power);
    wire signed [31:0] exponent_root=-(exponent_x>>>1)-int'(exponent_x[0] || !exact_power);
    wire signed [31:0] exponent_result=square_root ? exponent_root : exponent_rcp;
    wire signed [31:0] result_quantum=exponent_result < -126 ? -149 : exponent_result-23;
    wire signed [31:0] numerator_power=-quantum-(square_root ? 2*result_quantum : result_quantum);
    wire [PRECISION-1:0] numerator=PRECISION'(1)<<numerator_power;
    wire known=is_nan || is_inf || is_zero || (square_root && negative) || exponent_result>=128;
    wire [31:0] known_value=is_nan || (square_root && negative && !is_zero) ? 32'h7fc00000 :
        is_inf ? {negative,31'b0} : {negative,31'h7f800000};

    // Starting with a partial significand m, retain m*s and m*m*s.
    // Testing the next bit 2^j uses only shifts and additions, with
    // (m+2^j)^2*s = m*m*s + (m*s << (j+1)) + (s << (2*j)).
    function automatic [SELECT_STATE-1:0] choose_six(
        input [SELECT_STATE-1:0] previous,
        input [PRECISION-1:0] target,
        input [23:0] divisor,
        input root,
        input integer highest
    );
        reg [23:0] partial;
        reg [PRECISION-1:0] multiple,square,trial_multiple,trial_square;
        integer j;
        begin
            {partial,multiple,square}=previous;
            for(j=highest;j>highest-6;j=j-1)begin
                trial_multiple=multiple+(PRECISION'(divisor)<<j);
                trial_square=square+(multiple<<(j+1))+(PRECISION'(divisor)<<(2*j));
                if((root ? trial_square : trial_multiple)<=target)begin
                    partial[j]=1;
                    multiple=trial_multiple;
                    square=trial_square;
                end
            end
            choose_six={partial,multiple,square};
        end
    endfunction

    reg [SELECT_STATE-1:0] choices [0:3];
    reg [PRECISION-1:0] targets [0:3];
    reg [23:0] digits [0:3];
    reg signed [9:0] powers [0:3];
    reg [31:0] exceptional [0:3];
    reg [3:0] valid,roots,negative_at_stage,is_exceptional;
    integer stage;
    always @(posedge clk)begin
        valid<={valid[2:0],enable};
        roots<={roots[2:0],square_root};
        negative_at_stage<={negative_at_stage[2:0],negative};
        is_exceptional<={is_exceptional[2:0],known};
        if(enable)begin
            choices[0]<=choose_six(SELECT_STATE'(0),numerator,significand,square_root,23);
            targets[0]<=numerator;
            digits[0]<=significand;
            powers[0]<=10'(exponent_result);
            exceptional[0]<=known_value;
        end
        for(stage=1;stage<4;stage=stage+1)
            if(valid[stage-1])begin
                choices[stage]<=choose_six(choices[stage-1],targets[stage-1],digits[stage-1],
                                           roots[stage-1],23-6*stage);
                targets[stage]<=targets[stage-1];
                digits[stage]<=digits[stage-1];
                powers[stage]<=powers[stage-1];
                exceptional[stage]<=exceptional[stage-1];
            end
    end

    wire [23:0] retained;
    wire [PRECISION-1:0] multiple,square;
    assign {retained,multiple,square}=choices[3];
    wire [PRECISION-1:0] midpoint=roots[3] ? (square<<2)+(multiple<<2)+PRECISION'(digits[3]) :
                                      (multiple<<1)+PRECISION'(digits[3]);
    wire [PRECISION-1:0] exact=targets[3]<<(roots[3] ? 2 : 1);
    wire round_up=exact>midpoint || (exact==midpoint && retained[0]);
    wire [24:0] rounded=25'(retained)+25'(round_up);
    wire [30:0] result_magnitude=powers[3]< -126 ? 31'(rounded) :
                                 31'((int'(powers[3])+126)<<23)+31'(rounded);
    wire [31:0] raw=is_exceptional[3] ? exceptional[3] : {negative_at_stage[3],result_magnitude};
    always @(posedge clk)if(valid[3])result<=quantize_approximation(raw);
endmodule
