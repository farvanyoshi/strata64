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

    `include "strata_f32_round.svh"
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

    always @(posedge clk) if(sum_valid) result <= special2 ? special_value2 : pack(sign,magnitude,quantum);
endmodule
