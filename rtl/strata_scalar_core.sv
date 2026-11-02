// Single-context fetched scalar core. Instruction reads are synchronous and
// banked 16 ways, so every <=12-syllable bundle can cross a 64-byte boundary.
// Host writes are accepted only while stopped. No external bus/OS is implied.
module strata_scalar_core #(
    parameter integer CODE_WORDS=32768,
    parameter integer LOCAL_BYTES=524288
)(
    input wire clk,input wire reset,input wire start,
    input wire [31:0] program_words,
    input wire trap_resume,input wire trap_register_write,input wire [5:0] trap_register,input wire [63:0] trap_value,
    output wire trap_ready,output wire [31:0] fault_pc,output wire [63:0] fault_cycle,output wire [2:0] fault_cause,
    input wire code_write,input wire [$clog2(CODE_WORDS)-1:0] code_address,input wire [31:0] code_data,
    input wire target_write,input wire [$clog2(CODE_WORDS)-1:0] target_address,input wire [31:0] target_data,
    input wire trap_branch_write,input wire [2:0] trap_branch_register,
    input wire [2:0] debug_branch_register,output wire [63:0] debug_branch_value,
    input wire local_write,input wire [$clog2(LOCAL_BYTES/8)-1:0] local_address,input wire [63:0] local_data,
    output reg running,output wire halted,output wire fault,
    output wire [31:0] pc,output wire [63:0] cycle,
    output wire issue_valid,output wire pipeline_busy,
    input wire [5:0] debug_register,output wire [63:0] debug_value,
    input wire [$clog2(LOCAL_BYTES/8)-1:0] debug_local_address,output wire [63:0] debug_local_value
);
    generate if(CODE_WORDS<32 || (CODE_WORDS & (CODE_WORDS-1))!=0 || LOCAL_BYTES<16 || (LOCAL_BYTES & (LOCAL_BYTES-1))!=0)begin:invalid_parameters
        initial $fatal(1,"CODE_WORDS and LOCAL_BYTES must be supported powers of two");
    end endgenerate
    localparam integer ROWS=CODE_WORDS/16;
    reg [31:0] bank_read [0:15];
    reg [31:0] fetch_pc, code_limit;
    reg [31:0] return_targets [0:CODE_WORDS/32-1];
    wire [63:0] return_address;
    localparam integer TA=($clog2(CODE_WORDS/32)>0)?$clog2(CODE_WORDS/32):1;
    wire [TA-1:0] return_word=TA'(return_address>>5);
    wire return_allowed=(return_address<{32'b0,code_limit}) && (return_address<64'(CODE_WORDS)) && return_targets[return_word][return_address[4:0]];
    always @(posedge clk)begin
        if(!reset && !running && !fault && !start && target_write && 32'(target_address)<CODE_WORDS/32)return_targets[TA'(target_address)]<=target_data;
    end
    wire [31:0] preview_pc;
    wire engine_ready;
    reg [383:0] bundle;
    reg [3:0] length;
    reg fetch_fault;
    integer k;
    wire accepted_start=start && !running;
    wire accepted_resume=trap_resume && trap_ready;
    assign trap_ready=fault && !pipeline_busy;
    wire fetch_enable=accepted_start || accepted_resume || (running && engine_ready);
    wire [31:0] requested_pc=accepted_start?32'b0:(accepted_resume?pc:preview_pc);
    genvar bank;
    generate for(bank=0;bank<16;bank=bank+1)begin:banks
        reg [31:0] words [0:ROWS-1];
        wire [31:0] row;
        if(bank==15)begin:last_bank
            assign row=(requested_pc>>4);
        end else begin:other_bank
            assign row=(requested_pc>>4)+(requested_pc[3:0]>=4'(bank+1)?32'd1:32'd0);
        end
        always @(posedge clk)begin
            if(!reset && !running && !fault && !start && code_write && code_address[3:0]==4'(bank))words[code_address[$clog2(CODE_WORDS)-1:4]]<=code_data;
            if(fetch_enable)begin
                if(row<ROWS)bank_read[bank]<=words[row[$clog2(ROWS)-1:0]];
                else bank_read[bank]<=0;
            end
        end
    end endgenerate
    always @* begin
        bundle=0;length=0;fetch_fault=(code_limit==0 || code_limit>CODE_WORDS);
        for(k=0;k<12;k=k+1)begin
            if(length==0)begin
                if(fetch_pc+32'(k)>=code_limit)fetch_fault=1;
                bundle[k*32 +:32]=bank_read[(int'(fetch_pc[3:0])+k)%16];
                if(bank_read[(int'(fetch_pc[3:0])+k)%16][31])length=4'(k+1);
            end
        end
        if(length==0 || fetch_pc!=pc)fetch_fault=1;
    end
    assign issue_valid=running && engine_ready;
    always @(posedge clk)begin
        if(reset)begin running<=0;fetch_pc<=0;code_limit<=0;end
        else if(start && !running)begin running<=1;fetch_pc<=0;code_limit<=program_words;end
        else if(accepted_resume)begin running<=1;fetch_pc<=pc;end
        else begin
            if(fetch_enable)fetch_pc<=requested_pc;
            if(halted || (fault && !pipeline_busy))running<=0;
        end
    end
    strata_scalar_issue #(.LOCAL_BYTES(LOCAL_BYTES)) engine(
        .trap_resume(accepted_resume),.trap_register_write(trap_register_write && trap_ready),.trap_register(trap_register),.trap_value(trap_value),
        .trap_branch_write(trap_branch_write && trap_ready),.trap_branch_register(trap_branch_register),
        .program_words(code_limit),.return_allowed(return_allowed),.return_address(return_address),
        .debug_branch_register(debug_branch_register),.debug_branch_value(debug_branch_value),
        .fault_pc(fault_pc),.fault_cycle(fault_cycle),.fault_cause(fault_cause),
        .clk(clk),.reset(reset || (start && !running)),.bundle_valid(running),.bundle_fault(fetch_fault),
        .host_local_write(local_write && !running && !start),.host_local_address(local_address),.host_local_data(local_data),
        .debug_local_address(debug_local_address),.debug_local_value(debug_local_value),
        .preview_pc(preview_pc),.pipeline_busy(pipeline_busy),
        .bundle_words(bundle),.bundle_length(length),.issue_ready(engine_ready),.pc(pc),.cycle(cycle),.halted(halted),.fault(fault),
        .debug_register(debug_register),.debug_value(debug_value)
    );
endmodule
