// Fetched-core execution stage: two local-memory lanes and two integer lanes.
// External loader must verify against the rtl-scalar-core feature profile.
module strata_scalar_issue #(parameter integer LOCAL_BYTES=524288, parameter bit V1_ENCODING=0) (
    input wire clk, input wire reset, input wire startup_boundary,
    input wire bundle_valid,
    input wire bundle_fault,
    input wire trap_resume,
    input wire trap_register_write,
    input wire trap_branch_write,
    input wire trap_counter_write,output wire [63:0] debug_counter,
    output wire counter_begin,output wire counted_taken,
    input wire [2:0] trap_branch_register,
    input wire [31:0] program_words,
    input wire prepared_ready,input wire prepared_token,
    output wire [63:0] transfer_address,output wire [2:0] transfer_register,
    output wire transfer_register_only,output wire transfer_candidate,
    output wire preparation_request,output wire [2:0] preparation_register,
    output wire [63:0] preparation_address,output reg [7:0] branch_invalidate,
    output wire accepted_issue,output wire cycle_advance,output wire accepted_halt,
    input wire return_allowed,
    output wire [63:0] return_address,
    input wire [2:0] debug_branch_register,
    output wire [63:0] debug_branch_value,
    input wire [5:0] trap_register,
    input wire [63:0] trap_value,
    output reg [31:0] fault_pc,
    output reg [63:0] fault_cycle,
    output reg [2:0] fault_cause,
    input wire host_local_write,
    input wire [$clog2(LOCAL_BYTES/8)-1:0] host_local_address,
    input wire [63:0] host_local_data,
    input wire [$clog2(LOCAL_BYTES/8)-1:0] debug_local_address,
    output wire [63:0] debug_local_value,
    output wire [31:0] preview_pc,
    output wire pipeline_busy,
    input wire [383:0] bundle_words,
    input wire [3:0] bundle_length,
    output wire issue_ready,
    output reg [31:0] pc,
    output reg [63:0] cycle,
    output reg halted, output reg fault,
    input wire [5:0] debug_register,
    output wire [63:0] debug_value
);
    `include "isa_constants.svh"
    localparam [8:0] OP_V1_LD_LSW_U = {3'd0, 6'd17};
    wire issue_fire;
    reg [63:0] r [0:63];
    reg [63:0] breg [0:7];
    reg [63:0] lc,counter_value;
    reg counter_write;
    reg [1:0] bwrite_en;
    reg call_write;
    reg [63:0] local_words [0:LOCAL_BYTES/8-1];
    reg [31:0] memory_word [0:1];
    integer memory_lanes;
    reg [63:0] memory_address [0:1];
    reg [63:0] memory_store_data [0:1];
    reg [3:0] memory_width [0:1];
    reg [5:0] memory_destination [0:1];
    reg [1:0] memory_load, memory_store, memory_active, memory_unsigned_word;
    reg [1:0] load_unsigned_word;
    reg [2:0] latency [0:1];
    reg [127:0] product;
    // Different operation latencies use distinct writeback paths; variable-depth
    // pipelines must never overwrite a value from an earlier issue.
    reg [1:0] load_valid [0:1];
    reg [5:0] load_rd [0:1][0:1];
    reg [63:0] load_data [0:1];
    reg [63:0] load_raw [0:1];
    reg [3:0] load_width [0:1];
    reg [2:0] load_offset [0:1];
    wire [63:0] load_shifted [0:1];
    wire [63:0] load_converted [0:1];
    genvar convert;
    generate for(convert=0;convert<2;convert=convert+1)begin:load_conversion
        assign load_shifted[convert]=load_raw[convert] >> (load_offset[convert]*8);
        assign load_converted[convert]=load_width[convert]==1?{56'b0,load_shifted[convert][7:0]}:
            load_width[convert]==4?{{32{load_shifted[convert][31] && !load_unsigned_word[convert]}},load_shifted[convert][31:0]}:load_shifted[convert];
    end endgenerate
    reg [1:0] low_valid [0:1];
    reg [5:0] low_rd [0:1][0:1];
    reg [63:0] low_data [0:1][0:1];
    reg [2:0] high_valid [0:1];
    reg [5:0] high_rd [0:1][0:2];
    reg [63:0] high_data [0:1][0:2];
    reg [15:0] predicates;
    reg [63:0] bubble_count;
    reg [31:0] lane_word [0:1];
    reg [63:0] lane_immediate [0:1];
    reg [31:0] branch_word;
    reg [63:0] branch_immediate;
    reg branch_valid;
    reg [63:0] values [0:1];
    reg [5:0] destinations [0:1];
    reg [1:0] write_en;
    reg [15:0] next_predicates;
    reg [31:0] next_pc;
    reg [63:0] duration;
    reg stop_halt, decode_fault;
    reg [2:0] decoded_cause;
    reg [31:0] w;
    reg [30:0] e;
    reg [63:0] a,b,value,immediate;
    reg [61:0] packed_immediate;
    reg [8:0] operation;
    reg [5:0] rd,ra,rb;
    reg active,cond,seen_stop;
    integer k,lane,n_ext,j,bit_index;
    // This scan is independent of target-buffer readiness. Keeping the lookup
    // address outside the execution decoder avoids a combinational feedback path.
    reg [30:0] control_word;
    reg [63:0] preparation_displacement;
    reg [39:0] preparation_bits;
    integer scan;
    always @* begin
        control_word=0;preparation_bits=0;preparation_displacement=0;
        for(scan=0;scan<12;scan=scan+1)begin
            if(scan<bundle_length && bundle_words[scan*32+28 +:3]==4)begin
                control_word=bundle_words[scan*32 +:31];
                preparation_bits={{28{control_word[11]}},control_word[11:0]};
                if(scan+1<bundle_length && bundle_words[(scan+1)*32+28 +:3]==5)
                    preparation_bits={bundle_words[(scan+1)*32 +:28],control_word[11:0]};
                preparation_displacement={{24{preparation_bits[39]}},preparation_bits};
            end
        end
    end
    wire [8:0] control_operation={control_word[30:28],control_word[23:18]};
    assign transfer_register=control_word[14:12];
    assign transfer_register_only=control_operation==OP_BR_REG;
    assign transfer_candidate=predicates[control_word[27:24]] &&
        (control_operation==OP_BR_REG || control_operation==OP_BR_CALL || control_operation==OP_BR_RET);
    assign transfer_address=control_operation==OP_BR_CALL ?
        {32'b0,pc}+{60'b0,bundle_length}+{{46{control_word[17]}},control_word[17:0]} :
        breg[control_operation==OP_BR_REG ? control_word[14:12] : 3'b0];
    assign debug_counter=lc;
    assign counter_begin=issue_fire && (control_operation==OP_LC_SET || control_operation==OP_BR_CLOOP);
    assign counted_taken=issue_fire && control_operation==OP_BR_CLOOP && lc!=0;
    assign preparation_address={32'b0,pc}+{60'b0,bundle_length}+preparation_displacement;
    assign preparation_register=control_word[14:12];
    assign preparation_request=issue_fire && control_operation==OP_BPREP;
    assign accepted_issue=issue_fire;
    assign accepted_halt=issue_fire && stop_halt;
    assign cycle_advance=!halted && ((!fault && (bubble_count!=0 ||
        (bundle_valid && ((!decode_fault && !bundle_fault) || pipeline_busy)))) || (fault && pipeline_busy));
    assign preview_pc=next_pc;
    assign return_address=breg[0];
    assign debug_branch_value=breg[debug_branch_register];
    assign debug_local_value=local_words[debug_local_address];
    assign pipeline_busy=(|load_valid[0]) || (|load_valid[1]) || (|low_valid[0]) || (|low_valid[1]) || (|high_valid[0]) || (|high_valid[1]);
    assign issue_ready=!halted && !fault && bubble_count==0;
    assign debug_value=debug_register==0 ? 64'b0 : r[debug_register];
    always @* begin
        bwrite_en=0;call_write=0;branch_invalidate=0;counter_write=0;counter_value=lc;
        write_en=0; values[0]=0;values[1]=0;destinations[0]=0;destinations[1]=0;
        memory_lanes=0;memory_word[0]=0;memory_word[1]=0;
        memory_unsigned_word=0;memory_load=0;memory_store=0;memory_active=0;product=0;
        for(k=0;k<2;k=k+1)begin
            memory_address[k]=0;memory_store_data[k]=0;
            memory_width[k]=0;memory_destination[k]=0;latency[k]=1;
        end
        lane_word[0]=0;lane_word[1]=0;lane_immediate[0]=0;lane_immediate[1]=0;
        branch_word=0;branch_immediate=0;branch_valid=0;
        next_pc=pc+{28'b0,bundle_length};next_predicates=predicates;
        duration=1;stop_halt=0;decode_fault=0;decoded_cause=6;
        w=0;e=0;a=0;b=0;value=0;immediate=0;packed_immediate=0;
        operation=0;rd=0;ra=0;rb=0;active=0;cond=0;seen_stop=0;
        lane=0;n_ext=0;bit_index=0;
        if(bundle_length==0 || bundle_length>12)decode_fault=1;
        // Route variable-length syllables to exactly two execution lanes.
        // Do not instantiate one ALU per possible syllable position.
        for(k=0;k<12;k=k+1)begin
            if(k<bundle_length)begin
                w=bundle_words[k*32 +:32];
                if(seen_stop)decode_fault=1;
                if(w[31])seen_stop=1;
                if(w[30:28]!=5)begin
                    packed_immediate={56'b0,w[5:0]};n_ext=0;
                    for(j=1;j<=2;j=j+1)begin
                        if(k+j<bundle_length)begin
                            e=bundle_words[(k+j)*32 +:31];
                            if(e[30:28]==5 && (j==1 || n_ext==1))begin
                                if(j==1)packed_immediate[33:6]=e[27:0];
                                else packed_immediate[61:34]=e[27:0];
                                n_ext=n_ext+1;
                            end
                        end
                    end
                    case(n_ext)
                        0:immediate={{58{w[5]}},w[5:0]};
                        1:immediate={{30{packed_immediate[33]}},packed_immediate[33:0]};
                        default:immediate={{2{packed_immediate[61]}},packed_immediate};
                    endcase
                    if(({w[30:28],w[23:18]}==OP_BGET || {w[30:28],w[23:18]}==OP_BSET || {w[30:28],w[23:18]}==OP_BR_CALL || {w[30:28],w[23:18]}==OP_BR_RET || {w[30:28],w[23:18]}==OP_BR_REG || {w[30:28],w[23:18]}==OP_LC_GET || {w[30:28],w[23:18]}==OP_LC_SET || {w[30:28],w[23:18]}==OP_BR_CLOOP) && n_ext!=0)decode_fault=1;
                    if({w[30:28],w[23:18]}==OP_BPREP && n_ext>1)decode_fault=1;
                    if(w[30:28]==0)begin
                        if(memory_lanes>=2)decode_fault=1;
                        else memory_word[memory_lanes]=w;
                        memory_lanes=memory_lanes+1;
                    end else if(w[30:28]==1)begin
                        if(lane>=2)decode_fault=1;
                        else begin lane_word[lane]=w;lane_immediate[lane]=immediate;end
                        lane=lane+1;
                    end else if(w[30:28]==4)begin
                        if(branch_valid)decode_fault=1;
                        branch_word=w;branch_immediate=immediate;branch_valid=1;
                    end else decode_fault=1;
                end
            end
        end
        if(!seen_stop)decode_fault=1;
        for(k=0;k<2;k=k+1)begin
            if(k<lane)begin
                w=lane_word[k];operation={w[30:28],w[23:18]};rd=w[17:12];ra=w[11:6];rb=w[5:0];
                a=ra==0 ? 64'b0 : r[ra];b=rb==0 ? 64'b0 : r[rb];
                active=predicates[w[27:24]];immediate=lane_immediate[k];value=0;
                case(operation)
                    OP_ADD:value=a+b;
                    OP_SUB:value=a-b;
                    OP_AND:value=a&b;
                    OP_OR:value=a|b;
                    OP_XOR:value=a^b;
                    OP_SHL:value=a<<b[5:0];
                    OP_SHR:value=a>>b[5:0];
                    OP_SRA:value=$signed(a)>>>b[5:0];
                    OP_ADDI:value=a+immediate;
                    OP_MOV:value=a;
                    OP_MOVI:value=immediate;
                    OP_LC_GET:begin if(ra!=0 || rb!=0)decode_fault=1;value=lc;end
                    OP_BGET:begin
                        if(ra>7 || rb!=0)decode_fault=1;
                        else value=breg[ra[2:0]];
                    end
                    OP_BSET:begin
                        if(rd>7 || rb!=0)decode_fault=1;
                        value=a;bwrite_en[k]=active;
                        if(active)branch_invalidate[rd[2:0]]=1;
                    end
                    OP_MUL,OP_MULHU,OP_MULHS:begin
                        product={64'b0,a}*{64'b0,b};
                        case(operation)
                            OP_MUL:begin value=product[63:0];latency[k]=3;end
                            OP_MULHU:begin value=product[127:64];latency[k]=4;end
                            default:begin value=product[127:64]-(a[63]?b:64'b0)-(b[63]?a:64'b0);latency[k]=4;end
                        endcase
                    end
                    OP_POPC:begin value=0;for(bit_index=0;bit_index<64;bit_index=bit_index+1)value=value+{63'b0,a[bit_index]};end
                    OP_CLZ:begin value=64;for(bit_index=0;bit_index<64;bit_index=bit_index+1)if(a[bit_index])value=64'(63-bit_index);end
                    OP_CTZ:begin value=64;for(bit_index=63;bit_index>=0;bit_index=bit_index-1)if(a[bit_index])value=64'(bit_index);end
                    OP_BSWAP:for(bit_index=0;bit_index<8;bit_index=bit_index+1)value[bit_index*8 +:8]=a[(7-bit_index)*8 +:8];
                    OP_CMP_EQ,OP_CMP_LT,OP_CMP_LTU:begin
                        case(operation)
                            OP_CMP_EQ:cond=a==b;
                            OP_CMP_LT:cond=$signed(a)<$signed(b);
                            default:cond=a<b;
                        endcase
                        if(rd<2 || rd>14 || rd[0])decode_fault=1;
                        else if(active)begin next_predicates[rd[3:0]]=cond;next_predicates[rd[3:0]+4'd1]=!cond;end
                    end
                    default:decode_fault=1;
                endcase
                values[k]=value;destinations[k]=rd;
                write_en[k]=active && rd!=0 && operation!=OP_CMP_EQ && operation!=OP_CMP_LT && operation!=OP_CMP_LTU && operation!=OP_BSET;
            end
        end
        for(k=0;k<2;k=k+1)begin
            if(k<memory_lanes)begin
                w=memory_word[k];operation={w[30:28],w[23:18]};
                rd=w[17:12];ra=w[11:6];memory_destination[k]=rd;
                a=ra==0?64'b0:r[ra];memory_address[k]=a;
                memory_store_data[k]=rd==0?64'b0:r[rd];memory_active[k]=predicates[w[27:24]];
                case(operation)
                    OP_LD_LSD:begin memory_load[k]=1;memory_width[k]=8;end
                    OP_LD_LSW:begin memory_load[k]=1;memory_width[k]=4;end
                    OP_V1_LD_LSW_U:begin
                        if(!V1_ENCODING)decode_fault=1;
                        memory_load[k]=1;memory_width[k]=4;memory_unsigned_word[k]=1;
                    end
                    OP_LD_LSB_U:begin memory_load[k]=1;memory_width[k]=1;end
                    OP_ST_LSD:begin memory_store[k]=1;memory_width[k]=8;end
                    OP_ST_LSW:begin memory_store[k]=1;memory_width[k]=4;end
                    OP_ST_LSB:begin memory_store[k]=1;memory_width[k]=1;end
                    default:decode_fault=1;
                endcase
                if(memory_active[k])begin
                    if(a>=64'(LOCAL_BYTES) || (a & ({60'b0,memory_width[k]}-1))!=0)begin decode_fault=1;decoded_cause=1;end
                end
            end
        end
        if(memory_lanes==2 && (&memory_active) && (|memory_store))begin
            if(memory_address[0]<memory_address[1]+{60'b0,memory_width[1]} &&
               memory_address[1]<memory_address[0]+{60'b0,memory_width[0]})begin decode_fault=1;decoded_cause=1;end
        end
        if(branch_valid)begin
            w=branch_word;operation={w[30:28],w[23:18]};active=predicates[w[27:24]];
            case(operation)
                OP_BR:if(active)begin next_pc=pc+{28'b0,bundle_length}+{{14{w[17]}},w[17:0]};duration=3;end
                OP_BR_CALL:begin
                    if(w[27:24]!=0 || bundle_length!=1 || pipeline_busy)decode_fault=1;
                    next_pc=pc+{28'b0,bundle_length}+{{14{w[17]}},w[17:0]};duration=prepared_ready?1:3;
                    if(next_pc>=program_words)begin decode_fault=1;decoded_cause=2;end
                    call_write=1;branch_invalidate[0]=1;
                end
                OP_BR_RET:begin
                    if(w[27:24]!=0 || w[17:0]!=0 || bundle_length!=1 || pipeline_busy)decode_fault=1;
                    if(!return_allowed)begin decode_fault=1;decoded_cause=2;end
                    next_pc=breg[0][31:0];duration=prepared_ready?1:3;
                end
                OP_LC_SET:begin
                    if(w[27:24]!=0 || w[17:12]!=0 || w[5:0]!=0)decode_fault=1;
                    counter_write=1;counter_value=w[11:6]==0?64'b0:r[w[11:6]];
                end
                OP_BR_CLOOP:begin
                    if(w[27:24]!=0)decode_fault=1;
                    if(lc!=0)begin
                        next_pc=pc+{28'b0,bundle_length}+{{14{w[17]}},w[17:0]};
                        counter_write=1;counter_value=lc-1;
                        if(next_pc>pc || next_pc>=program_words)begin decode_fault=1;decoded_cause=2;end
                    end
                end
                OP_BPREP:begin
                    if(w[27:24]!=0 || w[17:15]!=0)decode_fault=1;
                    if(preparation_address>={32'b0,program_words})begin decode_fault=1;decoded_cause=2;end
                end
                OP_BR_REG:begin
                    if(w[17:15]!=0 || w[11:0]!=0)decode_fault=1;
                    if(active)begin
                        if(!prepared_token || transfer_address>={32'b0,program_words})begin
                            if(!decode_fault)decoded_cause=2;decode_fault=1;
                        end
                        next_pc=transfer_address[31:0];duration=prepared_ready?1:3;
                    end
                end
                OP_NOP_N:if(active)duration=V1_ENCODING && branch_immediate==0 ? 64'd1 : branch_immediate;
                OP_HALT:if(active)stop_halt=1;
                default:decode_fault=1;
            endcase
        end
    end
    assign issue_fire=issue_ready && bundle_valid && !decode_fault && !bundle_fault;
    integer i,stage;
    always @(posedge clk)begin
        if(reset)begin
            pc<=0;cycle<=V1_ENCODING && startup_boundary?64'd1:64'd0;lc<=0;halted<=0;fault<=0;fault_cycle<=0;fault_pc<=0;fault_cause<=0;predicates<=16'b1;bubble_count<=0;
            for(i=0;i<64;i=i+1)r[i]<=0;
            for(i=0;i<8;i=i+1)breg[i]<=0;
            for(i=0;i<2;i=i+1)begin load_valid[i]<=0;low_valid[i]<=0;high_valid[i]<=0;end
        end else begin
            if(fault && !pipeline_busy)begin
                if(trap_register_write && trap_register!=0)r[trap_register]<=trap_value;
                if(trap_counter_write)lc<=trap_value;
                if(trap_branch_write)breg[trap_branch_register]<=trap_value;
                if(trap_resume)begin fault<=0;bubble_count<=0;end
            end
            // Older writeback drains before host handler servicing.
            for(i=0;i<2;i=i+1)begin
                if(load_valid[i][0] && load_rd[i][0]!=0)r[load_rd[i][0]]<=load_data[i];
                if(low_valid[i][0] && low_rd[i][0]!=0)r[low_rd[i][0]]<=low_data[i][0];
                if(high_valid[i][0] && high_rd[i][0]!=0)r[high_rd[i][0]]<=high_data[i][0];
                load_valid[i]<={1'b0,load_valid[i][1]};low_valid[i]<={1'b0,low_valid[i][1]};high_valid[i]<={1'b0,high_valid[i][2:1]};
                load_data[i]<=load_converted[i];load_rd[i][0]<=load_rd[i][1];
                low_data[i][0]<=low_data[i][1];low_rd[i][0]<=low_rd[i][1];
                for(stage=0;stage<2;stage=stage+1)begin high_data[i][stage]<=high_data[i][stage+1];high_rd[i][stage]<=high_rd[i][stage+1];end
            end
            if(!halted && !fault)begin
                if(bubble_count!=0)begin bubble_count<=bubble_count-1;cycle<=cycle+1;end
                else if(bundle_valid)begin
                    if(decode_fault || bundle_fault)begin
                        fault<=1;fault_pc<=pc;fault_cycle<=cycle;fault_cause<=bundle_fault?3'd2:decoded_cause;
                        if(pipeline_busy)cycle<=cycle+1;
                    end
                    else begin
                        for(i=0;i<2;i=i+1)begin
                            if(memory_active[i] && memory_load[i])load_valid[i][1]<=1;
                            if(bwrite_en[i])breg[destinations[i][2:0]]<=values[i];
                            if(write_en[i])begin
                                case(latency[i])
                                    3:begin low_valid[i][1]<=1;low_rd[i][1]<=destinations[i];low_data[i][1]<=values[i];end
                                    4:begin high_valid[i][2]<=1;high_rd[i][2]<=destinations[i];high_data[i][2]<=values[i];end
                                    default:r[destinations[i]]<=values[i];
                                endcase
                            end
                        end
                        if(counter_write)lc<=counter_value;
                        if(preparation_request)breg[preparation_register]<=preparation_address;
                        if(call_write)breg[0]<={32'b0,pc}+{60'b0,bundle_length};
                        predicates<=next_predicates;pc<=next_pc;cycle<=cycle+1;
                        bubble_count<=duration-1;halted<=stop_halt;
                    end
                end
            end else if(fault && pipeline_busy)cycle<=cycle+1;
        end
    end
    // A separate clocked memory process preserves synchronous read inference.
    // Byte enables permit non-overlapping stores to the same 64-bit word.
    integer m,byte_lane;
    always @(posedge clk)begin
        if(host_local_write && !reset)local_words[host_local_address]<=host_local_data;
        if(!reset && issue_fire)begin
            for(m=0;m<2;m=m+1)begin
                if(memory_active[m] && memory_load[m])begin
                    load_raw[m]<=local_words[memory_address[m][$clog2(LOCAL_BYTES)-1:3]];
                    load_unsigned_word[m]<=memory_unsigned_word[m];
                    load_width[m]<=memory_width[m];load_offset[m]<=memory_address[m][2:0];
                    load_rd[m][1]<=memory_destination[m];
                end
                if(memory_active[m] && memory_store[m])begin
                    for(byte_lane=0;byte_lane<8;byte_lane=byte_lane+1)begin
                        if(byte_lane>=int'(memory_address[m][2:0]) && byte_lane<int'(memory_address[m][2:0])+int'(memory_width[m]))
                            local_words[memory_address[m][$clog2(LOCAL_BYTES)-1:3]][byte_lane*8 +:8]<=memory_store_data[m][(byte_lane-int'(memory_address[m][2:0]))*8 +:8];
                    end
                end
            end
        end
    end
    // Valid bits have one procedural owner, independent of RAM inference.
    // Raw load data and destination stage 1 are driven only by the RAM process.
endmodule
