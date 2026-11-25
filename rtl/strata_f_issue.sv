// An F slot with independently scheduled writebacks at latencies 1..4.
// Structural validation uses the decoded fields before bundle issue.
module strata_f_issue #(parameter bit TYPED_VECTORS=0) (
    input wire clk, reset, launch_bundle, present, guard, has_extension,
    input wire [23:0] instruction,
    input wire [27:0] descriptor,
    input wire [31:0] scalar_a,scalar_b,scalar_c,
    input wire [255:0] vector_a,vector_b,vector_c,
    output wire [5:0] accumulator,
    output reg invalid,
    output wire busy,
    output wire [3:0] write_valid,write_vector,
    output wire [23:0] write_register,
    output wire [1023:0] write_data
);
    `define STRATA_F_FN(name) issue_``name
    `include "v1_f_fields.svh"
    `undef STRATA_F_FN
    `define STRATA_F32_FN(name) issue_``name
    `include "strata_f32_order.svh"
    `undef STRATA_F32_FN

    wire [5:0] op=instruction[23:18], rd=instruction[17:12], ra=instruction[11:6], rb=instruction[5:0];
    wire [3:0] ty=descriptor[3:0], dst_ty=descriptor[7:4], mode=descriptor[19:16];
    wire [5:0] auxiliary=descriptor[9:4];
    wire [5:0] encoded_acc=descriptor[15:10];
    wire explicit_acc=descriptor[20];
    assign accumulator=(op==VSEL || explicit_acc) ? encoded_acc : rd;
    wire raw=op>=VPERM;
    wire scalar_fp=op<=FMA;
    wire scalar_destination=scalar_fp || op==VEXT || op==VCMP || op==VRED_ADD ||
                            op==VRED_MAX || op==VFIND || op==VCMPEQB;
    wire float_type=ty==1;
    wire int_type=issue_is_integer_lane(ty);
    wire arithmetic=op<=VMUL || op==VFMA;
    wire fp_arithmetic=arithmetic && float_type;
    wire reduction=op==VRED_ADD || op==VRED_MAX;
    wire acc_op=op==FMA || op==VFMA || op==VDOT8;
    wire reads_b=!(op==VABS || op==VBCAST || op==VEXT || op==VCVT || reduction);
    wire read_a_scalar=scalar_fp || op==VBCAST;
    wire read_b_scalar=scalar_fp || op==VFIND;
    wire [1:0] lane_width=issue_lane_width_selector(ty);
    reg [2:0] latency;

    always @* begin
        invalid=0;
        latency=1;
        if(present)begin
            if((!scalar_destination && rd>31) || (!read_a_scalar && ra>31) ||
               (reads_b && !read_b_scalar && rb>31) || (!reads_b && rb!=0))
                invalid=1;
            if(raw)begin
                if(!TYPED_VECTORS || has_extension)invalid=1;
            end else begin
                if(!has_extension && op!=VFMA)invalid=1;
                case(op)
                    FADD,FSUB,FMUL,FMA:
                        if(!float_type)invalid=1;
                    VADD,VSUB,VMUL,VFMA,VBCAST,VEXT:
                        if(!float_type && !(TYPED_VECTORS && int_type))invalid=1;
                    VMIN,VMAX,VABS,VCMP,VSEL,VRED_ADD,VRED_MAX:
                        if(!TYPED_VECTORS || !(float_type || int_type))invalid=1;
                    VAND,VOR,VXOR,VSHL,VSHR,VSRA:
                        if(!TYPED_VECTORS || !int_type)invalid=1;
                    VCVT:if(!TYPED_VECTORS || !int_type || !issue_is_integer_lane(dst_ty))invalid=1;
                    VDOT8:if(!TYPED_VECTORS || ty!=3 || mode>1)invalid=1;
                    default:invalid=1;
                endcase
                if(acc_op)begin
                    if((descriptor & (op==VDOT8 ? ~28'h01ffc0f : ~28'h010fc0f))!=0 ||
                       (!explicit_acc && encoded_acc!=0) || (!scalar_fp && accumulator>31))invalid=1;
                end else if(op==VCMP)begin
                    if((descriptor & ~28'h00f000f)!=0 || mode>(float_type ? 4'd5 : 4'd9))invalid=1;
                end else if(op==VSEL)begin
                    if((descriptor & ~28'h000fc0f)!=0)invalid=1;
                end else if(op==VCVT)begin
                    if(descriptor[27:8]!=0)invalid=1;
                end else if(op==VEXT)begin
                    if(descriptor[27:10]!=0 ||
                       auxiliary>=(lane_width==2 ? 6'd8 : lane_width==1 ? 6'd16 : 6'd32))invalid=1;
                end else if(descriptor[27:4]!=0)invalid=1;
            end
            if(fp_arithmetic || reduction || op==VDOT8 ||
               (float_type && (op==VMIN || op==VMAX || op==VABS)))latency=4;
            else if(op==VMUL || op==VFMA)latency=3;
            else if(op==VCVT)latency=2;
        end
    end

    wire fire=present && guard && launch_bundle && (!scalar_destination || rd!=0);
    wire float_launch=fire && fp_arithmetic;
    wire [1:0] float_op=op==VFMA ? 2'd3 : op[1:0];
    wire [255:0] float_result;
    for(genvar n=0;n<8;n=n+1)begin:binary32
        wire [31:0] a=scalar_fp ? scalar_a : vector_a[n*32 +:32];
        wire [31:0] b=scalar_fp ? scalar_b : vector_b[n*32 +:32];
        wire [31:0] c=scalar_fp ? scalar_c : vector_c[n*32 +:32];
        localparam integer START=n*32;
        wire [31:0] lane_result;
        assign float_result[START +:32]=lane_result;
        strata_binary32 lane(.clk(clk),.enable(float_launch && (START==0 || !scalar_fp)),.op(float_op),
            .a(a),.b(b),.c(c),.result(lane_result));
    end

    wire [255:0] base_result=op==VBCAST ? {8{scalar_a}} :
        {224'b0,vector_a[auxiliary[2:0]*32 +:32]};
    wire [255:0] fast_result, later_result;
    wire [31:0] reduction_result;

    if(TYPED_VECTORS)begin:extended
        wire [31:0] integer_scalar;
        wire [255:0] integer_vector;
        strata_vector_integer ints(.opcode(op),.source_type(ty),.destination_type(op==VCVT ? dst_ty : ty),
            .compare(mode),.lane_index(auxiliary[4:0]),.a(vector_a),.b(vector_b),.acc(vector_c),
            .scalar_a(scalar_a),.selection(scalar_c),.vector_result(integer_vector),
            .scalar_result(integer_scalar));

        wire [255:0] permuted, float_simple;
        wire [31:0] byte_mask;
        wire [7:0] float_mask;
        for(genvar n=0;n<32;n=n+1)begin:bytes
            wire [7:0] index=vector_b[n*8 +:8];
            assign permuted[n*8 +:8]=index<32 ? vector_a[index[4:0]*8 +:8] : 8'b0;
            assign byte_mask[n]=vector_a[n*8 +:8]==index;
        end
        for(genvar n=0;n<8;n=n+1)begin:lanes
            wire [31:0] a=vector_a[n*32 +:32], b=vector_b[n*32 +:32];
            wire equal=issue_f32_eq(a,b), less=issue_f32_lt(a,b);
            assign float_mask[n]=issue_f32_nan(a[30:0]) || issue_f32_nan(b[30:0]) ? mode==1 :
                                  issue_cmp_condition(mode,equal,less,less);
            assign float_simple[n*32 +:32]=op==VABS ?
                (issue_f32_nan(a[30:0]) ? 32'h7fc00000 : {1'b0,a[30:0]}) :
                op==VSEL ? (scalar_c[n] ? a : b) : issue_f32_minmax(a,b,op==VMIN);
        end
        integer i;
        reg [5:0] byte_index;
        always @* begin
            byte_index=32;
            for(i=31;i>=0;i=i-1)
                if(vector_a[i*8 +:8]==scalar_b[7:0])byte_index=6'(i);
        end
        assign fast_result=op==VPERM ? permuted : op==VFIND ? {250'b0,byte_index} :
            op==VCMPEQB ? {224'b0,byte_mask} : int_type ?
            (scalar_destination ? {224'b0,integer_scalar} : integer_vector) :
            op==VCMP ? {248'b0,float_mask} : op==VSEL ? float_simple : base_result;
        assign later_result=float_type ? float_simple :
            scalar_destination ? {224'b0,integer_scalar} : integer_vector;
        strata_f32_reduce reduce(.clk(clk),.enable(fire && reduction && float_type),
            .maximum(op==VRED_MAX),.operands(vector_a),.result(reduction_result));
    end else begin:base
        assign fast_result=base_result;
        assign later_result=0;
        assign reduction_result=0;
    end

    reg valid2, vector2;
    reg [5:0] rd2;
    reg [255:0] data2;
    reg [1:0] valid3, vector3;
    reg [11:0] rd3;
    reg [511:0] data3;
    reg [2:0] valid4, vector4, select_fp, select_reduction;
    reg [17:0] rd4;
    reg [767:0] data4;
    assign busy=valid2 || (|valid3) || (|valid4);
    assign write_valid={valid4[0],valid3[0],valid2,fire && latency==1};
    assign write_vector={vector4[0],vector3[0],vector2,!scalar_destination};
    assign write_register={rd4[5:0],rd3[5:0],rd2,rd};
    wire [255:0] fp_published=vector4[0] ? float_result : {224'b0,float_result[31:0]};
    assign write_data={
        select_fp[0] ? fp_published : select_reduction[0] ? {224'b0,reduction_result} : data4[255:0],
        data3[255:0],data2,fast_result
    };
    always @(posedge clk)begin
        if(reset)begin valid2<=0;valid3<=0;valid4<=0;end
        else begin
            valid2<=fire && latency==2;
            vector2<=!scalar_destination;
            rd2<=rd;
            if(fire && latency==2)data2<=later_result;

            valid3<={fire && latency==3,valid3[1]};
            vector3<={!scalar_destination,vector3[1]};
            rd3<={rd,rd3[11:6]};
            if(fire && latency==3)data3[511:256]<=later_result;
            if(valid3[1])data3[255:0]<=data3[511:256];

            valid4<={fire && latency==4,valid4[2:1]};
            vector4<={!scalar_destination,vector4[2:1]};
            select_fp<={fp_arithmetic,select_fp[2:1]};
            select_reduction<={reduction && float_type,select_reduction[2:1]};
            rd4<={rd,rd4[17:6]};
            if(fire && latency==4)data4[767:512]<=later_result;
            if(valid4[2])data4[511:256]<=data4[767:512];
            if(valid4[1])data4[255:0]<=data4[511:256];
        end
    end
endmodule
