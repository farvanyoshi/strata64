// An F slot with independently scheduled writebacks at latencies 1..4.
// Structural validation uses the decoded fields before bundle issue.
module strata_f_issue #(parameter bit TYPED_VECTORS=0, parameter bit IEEE_FORMATS=0, parameter bit APPROXIMATIONS=0) (
    input wire clk, reset, launch_bundle, present, guard, has_extension,
    input wire [23:0] instruction,
    input wire [27:0] descriptor,
    input wire [63:0] scalar_a,scalar_b,scalar_c,
    input wire [255:0] vector_a,vector_b,vector_c,
    input wire scalar_a_poison,scalar_b_poison,scalar_c_poison,
    input wire vector_a_poison,vector_b_poison,vector_c_poison,
    input wire [5:0] scalar_destination_index,
    input wire [4:0] vector_destination_index,
    output wire [5:0] accumulator,
    output reg invalid,
    output wire busy,scalar_issue,
    output wire [4:0] write_valid,write_vector,write_poison,
    output wire [29:0] write_register,
    output wire [1279:0] write_data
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
    wire byte_operation=op>=VPERM;
    wire scalar_fp=op<=FMA;
    wire scalar_destination=scalar_fp || op==VEXT || op==VCMP || op==VRED_ADD ||
                            op==VRED_MAX || op==VFIND || op==VCMPEQB;
    wire [5:0] issued_destination=scalar_destination ? scalar_destination_index :
                                  {1'b0,vector_destination_index};
    wire binary32_type=ty==1;
    wire other_ieee=IEEE_FORMATS && (ty==0 || ty==2 || ty==6);
    wire float_type=binary32_type || other_ieee;
    wire int_type=issue_is_integer_lane(ty);
    wire arithmetic=op<=VMUL || op==VFMA;
    wire fp_arithmetic=arithmetic && float_type;
    wire reduction=op==VRED_ADD || op==VRED_MAX;
    wire acc_op=op==FMA || op==VFMA || op==VDOT8 || op==VDOT_B;
    wire approx=op==VRCP || op==VRSQ || op==VEXP2;
    wire reads_b=!(op==VABS || op==VBCAST || op==VEXT || op==VCVT || reduction || approx);
    wire read_a_scalar=scalar_fp || op==VBCAST;
    wire read_b_scalar=scalar_fp || op==VFIND;
    wire issued_poison=(read_a_scalar ? scalar_a_poison : vector_a_poison) ||
        (reads_b && (read_b_scalar ? scalar_b_poison : vector_b_poison)) ||
        (acc_op && (scalar_fp ? scalar_c_poison : vector_c_poison)) ||
        (op==VSEL && scalar_c_poison);
    wire [1:0] lane_width=issue_lane_width_selector(ty);
    wire [5:0] lane_count=other_ieee ? (ty==0 ? 6'd4 : 6'd16) :
                          lane_width==2 ? 6'd8 : lane_width==1 ? 6'd16 : 6'd32;
    reg [2:0] latency;

    always @* begin
        invalid=0;
        latency=1;
        if(present)begin
            if((!scalar_destination && rd>31) || (!read_a_scalar && ra>31) ||
               (reads_b && !read_b_scalar && rb>31) || (!reads_b && rb!=0))
                invalid=1;
            if(byte_operation)begin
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
                    VCVT:if(!TYPED_VECTORS || (IEEE_FORMATS ? ty>9 || dst_ty>9 :
                             !int_type || !issue_is_integer_lane(dst_ty)))invalid=1;
                    VDOT_B:if(!IEEE_FORMATS || !binary32_type)invalid=1;
                    VRCP,VRSQ,VEXP2:if(!APPROXIMATIONS || !binary32_type)invalid=1;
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
                       auxiliary>=lane_count)invalid=1;
                end else if(descriptor[27:4]!=0)invalid=1;
            end
            if(fp_arithmetic || reduction || op==VDOT8 || op==VDOT_B ||
               (float_type && (op==VMIN || op==VMAX || op==VABS)))latency=4;
            else if(approx)latency=6;
            else if(op==VMUL || op==VFMA)latency=3;
            else if(op==VCVT)latency=2;
        end
    end

    wire fire=present && guard && launch_bundle && (!scalar_destination || rd!=0);
    assign scalar_issue=fire && scalar_destination;
    wire float_launch=fire && fp_arithmetic && binary32_type;
    wire [1:0] float_op=op==VFMA ? 2'd3 : op[1:0];
    wire [255:0] float_result;
    for(genvar n=0;n<8;n=n+1)begin:binary32
        wire [31:0] a=scalar_fp ? scalar_a[31:0] : vector_a[n*32 +:32];
        wire [31:0] b=scalar_fp ? scalar_b[31:0] : vector_b[n*32 +:32];
        wire [31:0] c=scalar_fp ? scalar_c[31:0] : vector_c[n*32 +:32];
        localparam integer START=n*32;
        wire [31:0] lane_result;
        assign float_result[START +:32]=lane_result;
        strata_binary32 lane(.clk(clk),.enable(float_launch && (START==0 || !scalar_fp)),.op(float_op),
            .a(a),.b(b),.c(c),.result(lane_result));
    end

    wire [255:0] base_result=op==VBCAST ? {8{scalar_a[31:0]}} :
        {224'b0,vector_a[auxiliary[2:0]*32 +:32]};
    wire [255:0] base_fast_result, base_later_result;
    wire [31:0] reduction_result;

    if(TYPED_VECTORS)begin:extended
        wire [31:0] integer_scalar;
        wire [255:0] integer_vector;
        strata_vector_integer ints(.opcode(op),.source_type(ty),.destination_type(op==VCVT ? dst_ty : ty),
            .compare(mode),.lane_index(auxiliary[4:0]),.a(vector_a),.b(vector_b),.acc(vector_c),
            .scalar_a(scalar_a[31:0]),.selection(scalar_c[31:0]),.vector_result(integer_vector),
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
        assign base_fast_result=op==VPERM ? permuted : op==VFIND ? {250'b0,byte_index} :
            op==VCMPEQB ? {224'b0,byte_mask} : int_type ?
            (scalar_destination ? {224'b0,integer_scalar} : integer_vector) :
            op==VCMP ? {248'b0,float_mask} : op==VSEL ? float_simple : base_result;
        assign base_later_result=float_type ? float_simple :
            scalar_destination ? {224'b0,integer_scalar} : integer_vector;
        strata_f32_reduce reduce(.clk(clk),.enable(fire && reduction && binary32_type),
            .maximum(op==VRED_MAX),.operands(vector_a),.result(reduction_result));
    end else begin:base
        assign base_fast_result=base_result;
        assign base_later_result=0;
        assign reduction_result=0;
    end

    wire [255:0] fast_result, later_result, published_fp, published_dot;
    wire [63:0] published_reduction;
    wire [3:0] type_at_write;
    wire vector_at_write;
    if(IEEE_FORMATS)begin:wide_precision
        wire [255:0] arithmetic_result [0:2], short_result [0:2], simple_result [0:2];
        wire [63:0] reduced [0:2];
        wire [1:0] input_kind=ty==0 ? 2'd0 : ty==2 ? 2'd1 : 2'd2;
        wire [1:0] output_kind=type_at_write==0 ? 2'd0 : type_at_write==2 ? 2'd1 : 2'd2;
        for(genvar kind=0;kind<3;kind=kind+1)begin:formats
            localparam integer E=kind==0 ? 11 : kind==1 ? 8 : 5;
            localparam integer F=kind==0 ? 52 : kind==1 ? 7 : 10;
            localparam integer W=1+E+F, LANES=256/W, INDEX_BITS=$clog2(LANES);
            localparam [1:0] KIND=2'(kind);
            strata_ieee_vector #(.EXPONENT(E),.FRACTION(F)) unit(
                .clk(clk),.arithmetic_enable(fire && fp_arithmetic && other_ieee && input_kind==KIND),
                .reduction_enable(fire && reduction && other_ieee && input_kind==KIND),
                .opcode(op),.condition_mode(mode),.extract_lane(auxiliary[INDEX_BITS-1:0]),
                .scalar_a(scalar_a[W-1:0]),.scalar_b(scalar_b[W-1:0]),.scalar_c(scalar_c[W-1:0]),
                .selector(scalar_c[LANES-1:0]),.va(vector_a),.vb(vector_b),.vc(vector_c),
                .arithmetic_result(arithmetic_result[kind]),.short_result(short_result[kind]),
                .simple_result(simple_result[kind]),.reduction_result(reduced[kind]));
        end
        assign fast_result=other_ieee ? short_result[input_kind] : base_fast_result;
        wire [255:0] converted;
        strata_float_convert converter(.source_type(ty),.destination_type(dst_ty),
            .source(vector_a),.result(converted));
        assign later_result=op==VCVT && !(int_type && issue_is_integer_lane(dst_ty)) ?
            converted : other_ieee ? simple_result[input_kind] : base_later_result;
        for(genvar part=0;part<8;part=part+1)begin:bf16_dot
            localparam integer START=part*32;
            wire [31:0] lane_result;
            strata_bf16_dot dot(.clk(clk),.enable(fire && op==VDOT_B),
                .a0(vector_a[START +:16]),.a1(vector_a[START+16 +:16]),
                .b0(vector_b[START +:16]),.b1(vector_b[START+16 +:16]),
                .accumulator(vector_c[START +:32]),.result(lane_result));
            assign published_dot[START +:32]=lane_result;
        end
        wire [255:0] arithmetic_write=type_at_write==1 ? float_result : arithmetic_result[output_kind];
        wire [63:0] scalar_arithmetic=type_at_write==0 ? arithmetic_write[63:0] :
            type_at_write==1 ? {32'b0,arithmetic_write[31:0]} : {48'b0,arithmetic_write[15:0]};
        assign published_fp=vector_at_write ? arithmetic_write : {192'b0,scalar_arithmetic};
        assign published_reduction=type_at_write==1 ? {32'b0,reduction_result} : reduced[output_kind];
    end else begin:binary32_only
        wire unused_extra_bits=&{1'b0,scalar_a[63:32],scalar_b[63:32],scalar_c[63:32],type_at_write};
        assign fast_result=base_fast_result;
        assign later_result=base_later_result;
        assign published_fp=vector_at_write ? float_result : {224'b0,float_result[31:0]};
        assign published_reduction={32'b0,reduction_result};
        assign published_dot=0;
    end

    wire approx_busy, approx_write, approx_poison;
    wire [5:0] approx_destination;
    wire [255:0] approx_result;
    if(APPROXIMATIONS)begin:f32_approximation
        wire approx_fire=fire && approx;
        wire exponential=op==VEXP2;
        wire [255:0] reciprocal_value, exponential_value;
        for(genvar approx_lane=0;approx_lane<8;approx_lane=approx_lane+1)begin:lanes
            localparam integer START=approx_lane*32;
            wire [31:0] direct, power;
            strata_f32_reciprocal reciprocal(.clk(clk),.enable(approx_fire && !exponential),
                .square_root(op==VRSQ),.operand(vector_a[START +:32]),.result(direct));
            strata_f32_exp2 exp2(.clk(clk),.enable(approx_fire && exponential),
                .operand(vector_a[START +:32]),.result(power));
            assign reciprocal_value[START +:32]=direct;
            assign exponential_value[START +:32]=power;
        end
        reg [4:0] valid,is_exponential,poison;
        reg [29:0] destination;
        assign approx_busy=|valid;
        assign approx_write=valid[0];
        assign approx_poison=poison[0];
        assign approx_destination=destination[5:0];
        assign approx_result=is_exponential[0] ? exponential_value : reciprocal_value;
        always @(posedge clk)begin
            if(reset)valid<=0;
            else begin
                valid<={approx_fire,valid[4:1]};
                is_exponential<={exponential,is_exponential[4:1]};
                poison<={issued_poison,poison[4:1]};
                destination<={issued_destination,destination[29:6]};
            end
        end
    end else begin:no_approximation
        assign approx_busy=0;
        assign approx_write=0;
        assign approx_poison=0;
        assign approx_destination=0;
        assign approx_result=0;
    end

    reg valid2, vector2, poison2;
    reg [5:0] rd2;
    reg [255:0] data2;
    reg [1:0] valid3, vector3, poison3;
    reg [11:0] rd3;
    reg [511:0] data3;
    reg [2:0] valid4, vector4, poison4, select_fp, select_reduction, select_dot;
    reg [17:0] rd4;
    reg [11:0] format4;
    assign type_at_write=format4[3:0];
    assign vector_at_write=vector4[0];
    reg [767:0] data4;
    assign busy=valid2 || (|valid3) || (|valid4) || approx_busy;
    assign write_valid={approx_write,valid4[0],valid3[0],valid2,fire && latency==1};
    assign write_vector={1'b1,vector4[0],vector3[0],vector2,!scalar_destination};
    assign write_register={approx_destination,rd4[5:0],rd3[5:0],rd2,issued_destination};
    assign write_poison={approx_poison,poison4[0],poison3[0],poison2,issued_poison};
    wire [1279:0] result_data={
        approx_result,
        select_fp[0] ? published_fp : select_dot[0] ? published_dot :
            select_reduction[0] ? {192'b0,published_reduction} : data4[255:0],
        data3[255:0],data2,fast_result
    };
    for(genvar port=0;port<5;port=port+1)begin:zerofill_poison
        assign write_data[port*256 +:256]=write_poison[port] ? 256'b0 : result_data[port*256 +:256];
    end
    always @(posedge clk)begin
        if(reset)begin valid2<=0;valid3<=0;valid4<=0;end
        else begin
            valid2<=fire && latency==2;
            vector2<=!scalar_destination;
            poison2<=issued_poison;
            rd2<=issued_destination;
            if(fire && latency==2)data2<=later_result;

            valid3<={fire && latency==3,valid3[1]};
            vector3<={!scalar_destination,vector3[1]};
            poison3<={issued_poison,poison3[1]};
            rd3<={issued_destination,rd3[11:6]};
            if(fire && latency==3)data3[511:256]<=later_result;
            if(valid3[1])data3[255:0]<=data3[511:256];

            valid4<={fire && latency==4,valid4[2:1]};
            vector4<={!scalar_destination,vector4[2:1]};
            poison4<={issued_poison,poison4[2:1]};
            select_fp<={fp_arithmetic,select_fp[2:1]};
            select_dot<={op==VDOT_B,select_dot[2:1]};
            select_reduction<={reduction && float_type,select_reduction[2:1]};
            rd4<={issued_destination,rd4[17:6]};
            format4<={ty,format4[11:4]};
            if(fire && latency==4)data4[767:512]<=later_result;
            if(valid4[2])data4[511:256]<=data4[767:512];
            if(valid4[1])data4[255:0]<=data4[511:256];
        end
    end
endmodule
