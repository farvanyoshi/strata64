// Three compute stages, followed by architectural writeback at issue + 4.
// a/b/c hold raw IEEE binary32; op selects add, subtract, multiply or fused MAC.
module strata_binary32 (
    input wire clk,
    input wire enable,
    input wire [1:0] op,
    input wire [31:0] a, b, c,
    output reg [31:0] result
);
    localparam [31:0] CANONICAL_NAN = 32'h7fc00000;
    wire multiply = op[1];
    wire fused = op == 3;
    wire subtract = op == 1;
    wire [23:0] a_sig = {a[30:23] != 0, a[22:0]};
    wire [23:0] b_sig = {b[30:23] != 0, b[22:0]};
    wire [23:0] c_sig = {c[30:23] != 0, c[22:0]};
    wire a_inf = a[30:0] == 31'h7f800000;
    wire b_inf = b[30:0] == 31'h7f800000;
    wire c_inf = c[30:0] == 31'h7f800000;
    wire input_nan = a[30:0] > 31'h7f800000 || b[30:0] > 31'h7f800000 ||
                     (fused && c[30:0] > 31'h7f800000);
    wire product_inf = a_inf || b_inf;
    wire left_neg = a[31] ^ (multiply && b[31]);
    wire right_neg = fused ? c[31] : multiply ? left_neg : b[31] ^ subtract;
    wire invalid_product = multiply && ((a_inf && b_sig == 0) || (b_inf && a_sig == 0));
    wire left_inf = multiply ? product_inf : a_inf;
    wire right_inf = fused ? c_inf : !multiply && b_inf;
    wire invalid_sum = left_inf && right_inf && left_neg != right_neg;

    // Exact integer significands, scaled by 2^e.
    function automatic signed [10:0] scale(input [7:0] exponent);
        scale = (exponent == 0 ? 11'sd1 : $signed({3'b0,exponent})) - 11'sd150;
    endfunction
    reg [47:0] left_sig, right_sig;
    reg signed [10:0] left_scale, right_scale;
    reg left_sign, right_sign;
    reg product_valid, sum_valid;
    reg special1, special2;
    reg [31:0] special_value1, special_value2;
    always @(posedge clk) begin
        product_valid <= enable;
        sum_valid <= product_valid;
    end
    always @(posedge clk) if(enable) begin
        left_sig <= multiply ? a_sig * b_sig : {24'b0,a_sig};
        right_sig <= fused ? {24'b0,c_sig} : multiply ? 48'b0 : {24'b0,b_sig};
        left_scale <= scale(a[30:23]) + (multiply ? scale(b[30:23]) : 11'sd0);
        right_scale <= scale(fused ? c[30:23] : b[30:23]);
        left_sign <= left_neg;
        right_sign <= right_neg;
        special1 <= input_nan || invalid_product || left_inf || right_inf;
        special_value1 <= input_nan || invalid_product || invalid_sum ? CANONICAL_NAN :
                          {left_inf ? left_neg : right_neg, 8'hff, 23'b0};
    end

    function automatic [5:0] leading48(input [47:0] n);
        integer bit_index;
        begin
            leading48 = 0;
            for(bit_index=0;bit_index<48;bit_index=bit_index+1)
                if(n[bit_index]) leading48 = 6'(bit_index);
        end
    endfunction

    // Keep the leading bit at position 54 (55 is carry) and jam discarded
    // bits into bit 0. Both terms remain exact for exponent differences <= 7,
    // which includes every cancellation that can remove more than one top bit.
    // When jamming is needed, the larger term has at least seven low zero bits. The
    // jammed bit then preserves the side of each rounding midpoint after
    // either addition or subtraction.
    function automatic [55:0] align(
        input [47:0] sig,
        input [5:0] leading,
        input signed [10:0] difference
    );
        reg [55:0] normalized, shifted;
        begin
            normalized = {8'b0,sig} << (6'd54-leading);
            if(difference == 0) align = normalized;
            else if(difference >= 56) align = {55'b0,|sig};
            else begin
                shifted = normalized >> difference[5:0];
                align = {shifted[55:1], shifted[0] |
                         (normalized != (shifted << difference[5:0]))};
            end
        end
    endfunction

    wire [5:0] left_leading = leading48(left_sig), right_leading = leading48(right_sig);
    wire signed [10:0] left_top = left_scale + $signed({5'b0,left_leading});
    wire signed [10:0] right_top = right_scale + $signed({5'b0,right_leading});
    wire signed [10:0] common_top = (right_sig == 0 || (left_sig != 0 && left_top >= right_top)) ?
                                   left_top : right_top;
    wire [55:0] left_aligned = left_sig != 0 ?
        align(left_sig,left_leading,common_top-left_top) : 56'b0;
    wire [55:0] right_aligned = right_sig != 0 ?
        align(right_sig,right_leading,common_top-right_top) : 56'b0;
    reg [55:0] magnitude;
    reg signed [10:0] quantum;
    reg sign;
    always @(posedge clk) if(product_valid) begin
        special2 <= special1;
        special_value2 <= special_value1;
        quantum <= common_top - 11'sd54;
        if(left_sign == right_sign) begin
            magnitude <= left_aligned + right_aligned;
            sign <= left_sign;
        end else if(left_aligned >= right_aligned) begin
            magnitude <= left_aligned - right_aligned;
            sign <= left_sign && left_aligned != right_aligned;
        end else begin
            magnitude <= right_aligned - left_aligned;
            sign <= right_sign;
        end
    end

    function automatic [31:0] pack(
        input negative,
        input [55:0] n,
        input signed [10:0] base_scale
    );
        integer top, bit_index, exponent, cut;
        reg [55:0] kept, residue, midpoint;
        begin
            top = 0;
            for(bit_index=0;bit_index<56;bit_index=bit_index+1)
                if(n[bit_index]) top = bit_index;
            exponent = int'(base_scale) + top;
            // Normal: keep the top 24 bits. Subnormal: round at 2^-149.
            cut = exponent >= -126 ? top-23 : -149-int'(base_scale);
            kept = 0;
            residue = 0;
            midpoint = 0;
            if(cut <= 0) kept = n << (-cut);
            else if(cut <= 56) begin
                kept = n >> cut;
                residue = n ^ (kept << cut);
                midpoint = 56'd1 << (cut-1);
                if(residue > midpoint || (residue == midpoint && kept[0])) kept = kept+1;
            end
            if(n == 0) pack = {negative,31'b0};
            else if(exponent < -126) pack = {negative,7'b0,kept[23:0]};
            else begin
                if(kept[24]) begin
                    kept = kept >> 1;
                    exponent = exponent+1;
                end
                if(exponent > 127) pack = {negative,8'hff,23'b0};
                else pack = {negative,8'(exponent+127),kept[22:0]};
            end
        end
    endfunction

    always @(posedge clk) if(sum_valid) result <= special2 ? special_value2 : pack(sign,magnitude,quantum);
endmodule
