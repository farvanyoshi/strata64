// Admission for an append authorized by the trusted installation adapter.
// The adapter verifies contents. The guard limits uploads to inactive code
// and requires the complete new permission bank before the commit edge.
module strata_ifetch_append_guard #(
    parameter integer CODE_WORDS=32768
) (
    input wire clk,reset,eligible,
    input wire [127:0] current_epoch,expected_epoch,new_epoch,
    input wire [63:0] current_cycle,expected_cycle,
    input wire [31:0] current_entry,current_limit,expected_limit,new_entry,new_limit,
    input wire begin_append,commit_append,cancel_append,
    input wire code_write,target_write,
    input wire [31:0] code_address,target_address,
    output wire begin_accepted,commit_accepted,code_accepted,target_accepted,
    output reg pending,
    output reg [127:0] commit_epoch,
    output reg [31:0] commit_entry,commit_limit
);
    localparam integer TARGET_WORDS=CODE_WORDS/32;
    reg [127:0] old_epoch;
    reg [63:0] old_cycle;
    reg [31:0] old_limit,next_code,next_target;

    wire same_boundary=eligible && current_epoch==old_epoch &&
        current_cycle==old_cycle && current_limit==old_limit;
    assign begin_accepted=!reset && eligible && !pending && begin_append &&
        !commit_append && !cancel_append && current_epoch!=0 && !(&current_epoch) &&
        expected_epoch==current_epoch && expected_cycle==current_cycle &&
        expected_limit==current_limit && new_epoch==current_epoch+128'd1 &&
        current_limit!=0 && new_limit>current_limit && new_limit<=32'(CODE_WORDS) &&
        (new_entry==current_entry || (new_entry>=current_limit && new_entry<new_limit));
    wire may_upload=!reset && pending && same_boundary && !cancel_append &&
        !begin_append && !commit_append;
    assign code_accepted=may_upload && code_write &&
        code_address==next_code && next_code<commit_limit;
    assign target_accepted=may_upload && target_write &&
        target_address==next_target && next_target<32'(TARGET_WORDS);
    assign commit_accepted=!reset && pending && same_boundary && commit_append &&
        !cancel_append && !begin_append && !code_write && !target_write &&
        next_code==commit_limit && next_target==32'(TARGET_WORDS);

    always @(posedge clk)begin
        if(reset)begin
            pending<=0;old_epoch<=0;old_cycle<=0;old_limit<=0;
            commit_epoch<=0;commit_entry<=0;commit_limit<=0;next_code<=0;next_target<=0;
        end else if(begin_accepted)begin
            pending<=1;old_epoch<=current_epoch;old_cycle<=current_cycle;old_limit<=current_limit;
            commit_epoch<=new_epoch;commit_entry<=new_entry;commit_limit<=new_limit;
            next_code<=current_limit;next_target<=0;
        end else if(pending)begin
            if(cancel_append || !same_boundary || commit_accepted)pending<=0;
            else begin
                if(code_accepted)next_code<=next_code+32'd1;
                if(target_accepted)next_target<=next_target+32'd1;
            end
        end
    end
endmodule
