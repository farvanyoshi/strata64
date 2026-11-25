function automatic `STRATA_F32_FN(f32_nan)(input [30:0] magnitude);
    `STRATA_F32_FN(f32_nan)=magnitude>31'h7f800000;
endfunction

function automatic `STRATA_F32_FN(f32_eq)(input [31:0] a,b);
    `STRATA_F32_FN(f32_eq)=a==b || (a[30:0]==0 && b[30:0]==0);
endfunction

function automatic `STRATA_F32_FN(f32_lt)(input [31:0] a,b);
    `STRATA_F32_FN(f32_lt)=!`STRATA_F32_FN(f32_eq)(a,b) &&
        (a[31]!=b[31] ? a[31] : a[31] ? a[30:0]>b[30:0] : a[30:0]<b[30:0]);
endfunction

function automatic [31:0] `STRATA_F32_FN(f32_minmax)(input [31:0] a,b, input minimum);
    begin
        if(`STRATA_F32_FN(f32_nan)(a[30:0]))`STRATA_F32_FN(f32_minmax)=`STRATA_F32_FN(f32_nan)(b[30:0]) ? 32'h7fc00000 : b;
        else if(`STRATA_F32_FN(f32_nan)(b[30:0]))`STRATA_F32_FN(f32_minmax)=a;
        else if(a[30:0]==0 && b[30:0]==0)
            `STRATA_F32_FN(f32_minmax)={minimum ? a[31]|b[31] : a[31]&b[31],31'b0};
        else if(`STRATA_F32_FN(f32_eq)(a,b))`STRATA_F32_FN(f32_minmax)=a;
        else `STRATA_F32_FN(f32_minmax)=`STRATA_F32_FN(f32_lt)(a,b)==minimum ? a : b;
    end
endfunction
