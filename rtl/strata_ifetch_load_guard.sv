// Count fresh, consecutive writes before a stopped core accepts an image.
// The trusted verified loader validates code and bitmap contents.
module strata_ifetch_load_guard #(
    parameter integer CODE_WORDS=32768
) (
    input wire clk,reset,running,fault,start,code_write,target_write,
    input wire [31:0] code_address,target_address,program_words,
    input wire [127:0] install_epoch,execution_epoch,
    output wire accepted_start,accepted_code_write,accepted_target_write
);
    localparam integer TARGET_WORDS=CODE_WORDS/32;
    localparam integer CODE_COUNT_BITS=$clog2(CODE_WORDS+1);
    localparam integer TARGET_COUNT_BITS=$clog2(TARGET_WORDS+1);
    reg [CODE_COUNT_BITS-1:0] code_count;
    reg [TARGET_COUNT_BITS-1:0] target_count;

    wire stopped=!reset && !running && !fault;
    wire uploading=stopped && !start;
    assign accepted_code_write=uploading && code_write &&
        code_address==32'(code_count) && code_address<32'(CODE_WORDS);
    assign accepted_target_write=uploading && target_write &&
        target_address==32'(target_count) && target_address<32'(TARGET_WORDS);
    assign accepted_start=stopped && start && install_epoch!=0 && install_epoch>execution_epoch &&
        program_words!=0 && program_words<=32'(CODE_WORDS) &&
        program_words==32'(code_count) && 32'(target_count)==32'(TARGET_WORDS);

    always @(posedge clk)begin
        if(reset || accepted_start)begin
            code_count<=0;
            target_count<=0;
        end else begin
            if(accepted_code_write)code_count<=code_count+1'b1;
            if(accepted_target_write)target_count<=target_count+1'b1;
        end
    end
endmodule
