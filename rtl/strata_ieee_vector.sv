// Arithmetic, ordering and reduction for one additional IEEE lane format.
module strata_ieee_vector #(
    parameter integer EXPONENT=11,
    parameter integer FRACTION=52,
    parameter integer BIAS=(1<<(EXPONENT-1))-1,
    parameter integer WIDTH=1+EXPONENT+FRACTION,
    parameter integer LANES=256/WIDTH,
    parameter integer INDEX_WIDTH=$clog2(LANES)
)(
    input wire clk, arithmetic_enable, reduction_enable,
    input wire [5:0] opcode,
    input wire [3:0] condition_mode,
    input wire [INDEX_WIDTH-1:0] extract_lane,
    input wire [WIDTH-1:0] scalar_a,scalar_b,scalar_c,
    input wire [LANES-1:0] selector,
    input wire [255:0] va,vb,vc,
    output wire [255:0] arithmetic_result, short_result, simple_result,
    output wire [63:0] reduction_result
);
    `define STRATA_F_FN(name) fmt_``name
    `include "v1_f_fields.svh"
    `undef STRATA_F_FN
    `include "strata_ieee_layout.svh"
    `define STRATA_IEEE_FN(name) fmt_``name
    `include "strata_ieee_math.svh"
    `undef STRATA_IEEE_FN

    wire scalar=opcode<=FMA;
    wire [1:0] arithmetic_opcode=opcode==VFMA ? 2'd3 : opcode[1:0];
    wire [255:0] selected;
    wire [LANES-1:0] mask;
    for(genvar n=0;n<LANES;n=n+1)begin:lanes
        localparam integer START=n*WIDTH;
        wire [WIDTH-1:0] a_lane=va[START +:WIDTH], b_lane=vb[START +:WIDTH];
        wire equal=fmt_equal(a_lane,b_lane), less=fmt_less(a_lane,b_lane);
        wire nan_a=fmt_is_nan(a_lane[WIDTH-2:0]), nan_b=fmt_is_nan(b_lane[WIDTH-2:0]);
        assign selected[START +:WIDTH]=selector[n] ? a_lane : b_lane;
        assign simple_result[START +:WIDTH]=opcode==VABS ?
            (nan_a ? QUIET_NAN : {1'b0,a_lane[WIDTH-2:0]}) : fmt_minmax(a_lane,b_lane,opcode==VMIN);
        assign mask[n]=nan_a || nan_b ? condition_mode==1 :
                       fmt_cmp_condition(condition_mode,equal,less,less);
        wire [WIDTH-1:0] lane_result;
        strata_ieee_pipeline #(.EXPONENT(EXPONENT),.FRACTION(FRACTION)) lane(
            .clk(clk),.enable(arithmetic_enable && (!scalar || START==0)),.opcode(arithmetic_opcode),
            .input_a(scalar ? scalar_a : a_lane),.input_b(scalar ? scalar_b : b_lane),
            .input_c(scalar ? scalar_c : vc[START +:WIDTH]),.result(lane_result));
        assign arithmetic_result[START +:WIDTH]=lane_result;
    end
    assign short_result=opcode==VCMP ? 256'(mask) : opcode==VSEL ? selected :
        opcode==VBCAST ? {LANES{scalar_a}} : 256'(va[extract_lane*WIDTH +:WIDTH]);

    function automatic [WIDTH-1:0] reduction_node(input [WIDTH-1:0] left,right, input maximum);
        reduction_node=maximum ? fmt_minmax(left,right,0) : fmt_add(left,right);
    endfunction

    wire maximum=opcode==VRED_MAX;
    reg [1:0] valid,is_maximum;
    reg [WIDTH-1:0] first [0:3], second [0:1], third;
    // Four input groups feed the final two levels. A 16-lane format
    // evaluates its first two adjacent-pair levels in the first stage.
    for(genvar group=0;group<4;group=group+1)begin:reduce_inputs
        localparam integer FIRST=group*(LANES/4)*WIDTH;
        if(LANES==16)begin:four
            wire [WIDTH-1:0] left=reduction_node(va[FIRST +:WIDTH],va[FIRST+WIDTH +:WIDTH],maximum);
            wire [WIDTH-1:0] right=reduction_node(va[FIRST+2*WIDTH +:WIDTH],va[FIRST+3*WIDTH +:WIDTH],maximum);
            always @(posedge clk)if(reduction_enable)first[group]<=reduction_node(left,right,maximum);
        end else if(LANES==8)begin:pair
            always @(posedge clk)if(reduction_enable)
                first[group]<=reduction_node(va[FIRST +:WIDTH],va[FIRST+WIDTH +:WIDTH],maximum);
        end else begin:single
            always @(posedge clk)if(reduction_enable)first[group]<=va[FIRST +:WIDTH];
        end
    end
    integer index;
    always @(posedge clk)begin
        valid<={valid[0],reduction_enable};
        is_maximum<={is_maximum[0],maximum};
        if(valid[0])
            for(index=0;index<2;index=index+1)
                second[index]<=reduction_node(first[2*index],first[2*index+1],is_maximum[0]);
        if(valid[1])third<=reduction_node(second[0],second[1],is_maximum[1]);
    end
    assign reduction_result=64'(third);
endmodule
