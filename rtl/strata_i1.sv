// Experimental scalar integer issue engine, not a complete STRATA processor.
// Software must verify bundles against reference-scalar AND the rtl-i1 profile.
module strata_i1 (
    input wire clk, input wire reset,
    input wire bundle_valid,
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
    reg [63:0] r [0:63];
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
    reg [31:0] w;
    reg [30:0] e;
    reg [63:0] a,b,value,immediate;
    reg [61:0] packed_immediate;
    reg [8:0] operation;
    reg [5:0] rd,ra,rb;
    reg active,cond,seen_stop;
    integer k,lane,n_ext,j,bit_index;
    assign issue_ready=!halted && !fault && bubble_count==0;
    assign debug_value=debug_register==0 ? 64'b0 : r[debug_register];
    always @* begin
        write_en=0; values[0]=0;values[1]=0;destinations[0]=0;destinations[1]=0;
        lane_word[0]=0;lane_word[1]=0;lane_immediate[0]=0;lane_immediate[1]=0;
        branch_word=0;branch_immediate=0;branch_valid=0;
        next_pc=pc+{28'b0,bundle_length};next_predicates=predicates;
        duration=1;stop_halt=0;decode_fault=0;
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
                    if(w[30:28]==1)begin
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
                write_en[k]=active && rd!=0 && operation!=OP_CMP_EQ && operation!=OP_CMP_LT && operation!=OP_CMP_LTU;
            end
        end
        if(branch_valid)begin
            w=branch_word;operation={w[30:28],w[23:18]};active=predicates[w[27:24]];
            case(operation)
                OP_BR:if(active)begin next_pc=pc+{28'b0,bundle_length}+{{14{w[17]}},w[17:0]};duration=3;end
                OP_NOP_N:if(active)duration=branch_immediate;
                OP_HALT:if(active)stop_halt=1;
                default:decode_fault=1;
            endcase
        end
    end
    integer i;
    always @(posedge clk)begin
        if(reset)begin
            pc<=0;cycle<=0;halted<=0;fault<=0;predicates<=16'b1;bubble_count<=0;
            for(i=0;i<64;i=i+1)r[i]<=0;
        end else if(!halted && !fault)begin
            if(bubble_count!=0)begin bubble_count<=bubble_count-1;cycle<=cycle+1;end
            else if(bundle_valid)begin
                if(decode_fault)fault<=1;
                else begin
                    if(write_en[0])r[destinations[0]]<=values[0];
                    if(write_en[1])r[destinations[1]]<=values[1];
                    predicates<=next_predicates;pc<=next_pc;cycle<=cycle+1;
                    bubble_count<=duration-1;halted<=stop_halt;
                end
            end
        end
    end
endmodule
