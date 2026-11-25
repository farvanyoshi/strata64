// Integer lane operations. The F issue lane supplies the architectural
// timing and keeps the writeback paths independent.
module strata_vector_integer (
    input wire [5:0] opcode,
    input wire [3:0] source_type, destination_type, compare,
    input wire [4:0] lane_index,
    input wire [255:0] a,b,acc,
    input wire [31:0] scalar_a, selection,
    output reg [255:0] vector_result,
    output reg [31:0] scalar_result
);
    `define STRATA_F_FN(name) int_``name
    `include "v1_f_fields.svh"
    `undef STRATA_F_FN
    wire [1:0] source_width=int_lane_width_selector(source_type);
    wire [1:0] result_width=int_lane_width_selector(destination_type);
    wire signed_source=source_type>=3 && source_type<=5;
    wire [255:0] width_results [0:2];
    wire [31:0] width_scalar [0:2];

    // Widening conversions preserve the sign of a signed source. Inputs
    // outside the source lane count contribute zeros.
    function automatic [31:0] extend_lane(input [255:0] data,
        input integer lane, input [1:0] width, input signed_value);
        reg [7:0] byte_bits;
        reg [15:0] half_bits;
        begin
            case(width)
                0:begin
                    byte_bits=8'(data>>(lane*8));
                    extend_lane={{24{signed_value && byte_bits[7]}},byte_bits};
                end
                1:begin
                    half_bits=16'(data>>(lane*16));
                    extend_lane={{16{signed_value && half_bits[15]}},half_bits};
                end
                default:extend_lane=32'(data>>(lane*32));
            endcase
        end
    endfunction

    for(genvar size=0;size<3;size=size+1)begin:widths
        localparam integer WIDTH=8<<size, LANES=256/WIDTH, SHAMT=$clog2(WIDTH);
        wire [LANES-1:0] mask;
        wire [WIDTH-1:0] reduce [1:2*LANES-1];
        for(genvar i=0;i<LANES;i=i+1)begin:lanes
            wire [WIDTH-1:0] left=a[i*WIDTH +:WIDTH];
            wire [WIDTH-1:0] right=b[i*WIDTH +:WIDTH];
            wire ordered=signed_source ? $signed(left)<$signed(right) : left<right;
            wire [SHAMT-1:0] shift=right[SHAMT-1:0];
            wire signed [WIDTH-1:0] arithmetic_shift=$signed(left)>>>shift;
            wire [WIDTH-1:0] factor=left*right;
            reg [WIDTH-1:0] out;
            assign mask[i]=int_cmp_condition(compare,left==right,ordered,left<right);
            assign reduce[LANES+i]=left;
            assign width_results[size][i*WIDTH +:WIDTH]=out;
            always @* begin
                case(opcode)
                    VADD:out=left+right;
                    VSUB:out=left-right;
                    VMUL:out=factor;
                    VMIN:out=ordered ? left : right;
                    VMAX:out=ordered ? right : left;
                    VABS:out=signed_source && left[WIDTH-1] ? -left : left;
                    VSEL:out=selection[i] ? left : right;
                    VBCAST:out=WIDTH'(scalar_a);
                    VFMA:out=factor+acc[i*WIDTH +:WIDTH];
                    VCVT:out=WIDTH'(extend_lane(a,i,source_width,signed_source));
                    VAND:out=left&right;
                    VOR:out=left|right;
                    VXOR:out=left^right;
                    VSHL:out=left<<shift;
                    VSHR:out=left>>shift;
                    VSRA:out=signed_source ? WIDTH'(arithmetic_shift) : left>>shift;
                    default:out=0;
                endcase
            end
        end
        for(genvar node=1;node<LANES;node=node+1)begin:tree
            wire [WIDTH-1:0] lhs=reduce[2*node], rhs=reduce[2*node+1];
            wire less=signed_source ? $signed(lhs)<$signed(rhs) : lhs<rhs;
            assign reduce[node]=opcode==VRED_ADD ? lhs+rhs : less ? rhs : lhs;
        end
        assign width_scalar[size]=opcode==VCMP ? 32'(mask) :
            opcode==VEXT ? 32'(WIDTH'(a>>(lane_index*WIDTH))) : 32'(reduce[1]);
    end

    wire [255:0] dot_result;
    for(genvar lane=0;lane<8;lane=lane+1)begin:dot
        wire signed [16:0] product [0:3];
        for(genvar j=0;j<4;j=j+1)begin:elements
            localparam integer START=(4*lane+j)*8;
            wire signed [8:0] left=$signed({!compare[0] && a[START+7],a[START +:8]});
            wire signed [7:0] right=$signed(b[START +:8]);
            assign product[j]=left*right;
        end
        assign dot_result[32*lane +:32]=acc[32*lane +:32]+
            32'($signed(product[0]))+32'($signed(product[1]))+
            32'($signed(product[2]))+32'($signed(product[3]));
    end

    always @* begin
        vector_result=opcode==VDOT8 ? dot_result : width_results[result_width];
        scalar_result=width_scalar[source_width];
    end
endmodule
