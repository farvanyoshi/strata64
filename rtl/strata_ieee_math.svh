// Callers supply STRATA_IEEE_FN to prefix function names in their module.
function automatic `STRATA_IEEE_FN(is_nan)(input [WIDTH-2:0] magnitude_bits);
    `STRATA_IEEE_FN(is_nan)=magnitude_bits>INFINITY_BITS;
endfunction

function automatic [SIGNIFICAND-1:0] `STRATA_IEEE_FN(significand)(input [WIDTH-2:0] raw);
    `STRATA_IEEE_FN(significand)={|raw[WIDTH-2:FRACTION],raw[FRACTION-1:0]};
endfunction

function automatic signed [POWER-1:0] `STRATA_IEEE_FN(scale)(input [EXPONENT-1:0] raw_exponent);
    // Convert a biased exponent to the least-significant significand bit.
    `STRATA_IEEE_FN(scale)=POWER'(raw_exponent==0 ? 1-BIAS-FRACTION :
                                  int'({1'b0,raw_exponent})-BIAS-FRACTION);
endfunction

function automatic integer `STRATA_IEEE_FN(top_bit)(input [MAGNITUDE-1:0] bits);
    integer index;
    begin
        `STRATA_IEEE_FN(top_bit)=0;
        for(index=0;index<MAGNITUDE;index=index+1)
            if(bits[index])`STRATA_IEEE_FN(top_bit)=index;
    end
endfunction

function automatic [MAGNITUDE-1:0] `STRATA_IEEE_FN(aligned)(
    input [PRODUCT_WIDTH-1:0] integer_value,
    input integer leading, distance
);
    reg [MAGNITUDE-1:0] normalized, shifted;
    begin
        normalized=MAGNITUDE'(integer_value) << (WINDOW_TOP-leading);
        if(distance>=MAGNITUDE)`STRATA_IEEE_FN(aligned)=MAGNITUDE'(|integer_value);
        else begin
            shifted=normalized>>distance;
            // A nonzero discarded suffix makes bit zero sticky. When the
            // terms are close enough for deep cancellation the window holds
            // both terms exactly.
            shifted[0]=shifted[0] || normalized!=(shifted<<distance);
            `STRATA_IEEE_FN(aligned)=shifted;
        end
    end
endfunction

function automatic [SUM_WIDTH-1:0] `STRATA_IEEE_FN(combine)(
    input [PRODUCT_WIDTH-1:0] sig_a,sig_b,
    input signed [POWER-1:0] scale_a,scale_b,
    input sign_a,sign_b
);
    integer lead_a,lead_b,top_a,top_b,common;
    reg [MAGNITUDE-1:0] left,right,result_bits;
    reg negative;
    reg signed [POWER-1:0] result_scale;
    begin
        lead_a=`STRATA_IEEE_FN(top_bit)(MAGNITUDE'(sig_a));
        lead_b=`STRATA_IEEE_FN(top_bit)(MAGNITUDE'(sig_b));
        top_a=int'(scale_a)+lead_a;
        top_b=int'(scale_b)+lead_b;
        common=(sig_b==0 || (sig_a!=0 && top_a>=top_b)) ? top_a : top_b;
        left=sig_a==0 ? MAGNITUDE'(0) : `STRATA_IEEE_FN(aligned)(sig_a,lead_a,common-top_a);
        right=sig_b==0 ? MAGNITUDE'(0) : `STRATA_IEEE_FN(aligned)(sig_b,lead_b,common-top_b);
        result_scale=POWER'(common-WINDOW_TOP);
        if(sign_a==sign_b)begin
            result_bits=left+right;
            negative=sign_a;
        end else if(left>=right)begin
            result_bits=left-right;
            negative=sign_a && left!=right;
        end else begin
            result_bits=right-left;
            negative=sign_b;
        end
        `STRATA_IEEE_FN(combine)={negative,result_scale,result_bits};
    end
endfunction

function automatic [WIDTH-1:0] `STRATA_IEEE_FN(round_finite)(input [SUM_WIDTH-1:0] value);
    localparam integer MIN_NORMAL=1-BIAS, MIN_SUBNORMAL=1-BIAS-FRACTION;
    integer top,biased,cut,power_of_low_bit,actual_exponent;
    reg [MAGNITUDE-1:0] magnitude,kept,suffix,midpoint;
    reg signed [POWER-1:0] result_scale;
    reg negative;
    begin
        {negative,result_scale,magnitude}=value;
        power_of_low_bit=int'(result_scale);
        top=`STRATA_IEEE_FN(top_bit)(magnitude);
        actual_exponent=power_of_low_bit+top;
        cut=actual_exponent<MIN_NORMAL ? MIN_SUBNORMAL-power_of_low_bit : top-FRACTION;
        kept=0;
        suffix=0;
        midpoint=0;
        if(cut<=0)kept=magnitude<<(-cut);
        else if(cut<=MAGNITUDE)begin
            kept=magnitude>>cut;
            suffix=magnitude^(kept<<cut);
            midpoint=MAGNITUDE'(1)<<(cut-1);
            if(suffix>midpoint || (suffix==midpoint && kept[0]))kept=kept+MAGNITUDE'(1);
        end
        if(magnitude==0)`STRATA_IEEE_FN(round_finite)={negative,{(WIDTH-1){1'b0}}};
        else if(actual_exponent<MIN_NORMAL)
            // A carry out of the fraction is the smallest normal value.
            `STRATA_IEEE_FN(round_finite)={negative,{(EXPONENT-1){1'b0}},kept[FRACTION:0]};
        else begin
            biased=actual_exponent+BIAS;
            if(kept[SIGNIFICAND])begin
                kept=kept>>1;
                biased=biased+1;
            end
            if(biased>=((1<<EXPONENT)-1))`STRATA_IEEE_FN(round_finite)={negative,INFINITY_BITS};
            else `STRATA_IEEE_FN(round_finite)={negative,EXPONENT'(biased),kept[FRACTION-1:0]};
        end
    end
endfunction

function automatic `STRATA_IEEE_FN(equal)(input [WIDTH-1:0] a,b);
    `STRATA_IEEE_FN(equal)=a==b || (a[WIDTH-2:0]==0 && b[WIDTH-2:0]==0);
endfunction

function automatic `STRATA_IEEE_FN(less)(input [WIDTH-1:0] a,b);
    `STRATA_IEEE_FN(less)=!`STRATA_IEEE_FN(equal)(a,b) &&
        (a[WIDTH-1]!=b[WIDTH-1] ? a[WIDTH-1] :
         a[WIDTH-1] ? a[WIDTH-2:0]>b[WIDTH-2:0] : a[WIDTH-2:0]<b[WIDTH-2:0]);
endfunction

function automatic [WIDTH-1:0] `STRATA_IEEE_FN(minmax)(
    input [WIDTH-1:0] a,b, input minimum
);
    begin
        if(`STRATA_IEEE_FN(is_nan)(a[WIDTH-2:0]))
            `STRATA_IEEE_FN(minmax)=`STRATA_IEEE_FN(is_nan)(b[WIDTH-2:0]) ? QUIET_NAN : b;
        else if(`STRATA_IEEE_FN(is_nan)(b[WIDTH-2:0]))`STRATA_IEEE_FN(minmax)=a;
        else if(a[WIDTH-2:0]==0 && b[WIDTH-2:0]==0)
            `STRATA_IEEE_FN(minmax)={minimum ? a[WIDTH-1]|b[WIDTH-1] : a[WIDTH-1]&b[WIDTH-1],{(WIDTH-1){1'b0}}};
        else if(`STRATA_IEEE_FN(equal)(a,b))`STRATA_IEEE_FN(minmax)=a;
        else `STRATA_IEEE_FN(minmax)=`STRATA_IEEE_FN(less)(a,b)==minimum ? a : b;
    end
endfunction

function automatic [WIDTH-1:0] `STRATA_IEEE_FN(add)(input [WIDTH-1:0] a,b);
    begin
        if(`STRATA_IEEE_FN(is_nan)(a[WIDTH-2:0]) || `STRATA_IEEE_FN(is_nan)(b[WIDTH-2:0]) ||
           (a[WIDTH-2:0]==INFINITY_BITS && b[WIDTH-2:0]==INFINITY_BITS && a[WIDTH-1]!=b[WIDTH-1]))
            `STRATA_IEEE_FN(add)=QUIET_NAN;
        else if(a[WIDTH-2:0]==INFINITY_BITS)`STRATA_IEEE_FN(add)=a;
        else if(b[WIDTH-2:0]==INFINITY_BITS)`STRATA_IEEE_FN(add)=b;
        else `STRATA_IEEE_FN(add)=`STRATA_IEEE_FN(round_finite)(`STRATA_IEEE_FN(combine)(
            PRODUCT_WIDTH'(`STRATA_IEEE_FN(significand)(a[WIDTH-2:0])),
            PRODUCT_WIDTH'(`STRATA_IEEE_FN(significand)(b[WIDTH-2:0])),
            `STRATA_IEEE_FN(scale)(a[WIDTH-2:FRACTION]),`STRATA_IEEE_FN(scale)(b[WIDTH-2:FRACTION]),
            a[WIDTH-1],b[WIDTH-1]));
    end
endfunction
