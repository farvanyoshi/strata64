// Single-context global-memory port. External responses are offered at the
// beginning of a core boundary. The oldest pending allocation accepts one
// response per boundary; completed tags remain allocated until consumed.
module strata_async_port (
    input wire clk,reset,
    input wire [1:0] submit, input wire [7:0] submit_tags,
    input wire [11:0] submit_opcodes,
    input wire issue,
    output wire [1:0] allocation_conflict,
    output wire [255:0] submit_generations,submit_sequences,
    input wire response_valid,response_error,response_written,
    input wire [3:0] response_tag,
    input wire [127:0] response_generation,
    input wire [63:0] response_value,
    output wire response_accept,
    input wire wait_start,wait_fence,
    input wire wait_timed,wait_advance,
    input wire [63:0] wait_budget,
    input wire [3:0] wait_tag,
    input wire [5:0] wait_destination,
    output wire wait_admissible,
    output reg waiting,
    output wire wait_success,wait_failure,wait_deadline,
    output reg [5:0] result_destination,
    output wire [63:0] result_value,
    output reg [127:0] wait_sequence,
    output reg [3:0] failed_tag,
    output wire [127:0] failed_generation,
    output reg [15:0] irreversible,
    output wire quiet
);
    localparam [1:0] FREE=0,PENDING=1,SUCCESS=2,ERROR=3;
    localparam [5:0] LOAD=12,STORE=30,CAS=32;
    reg [1:0] state[0:15];
    reg [127:0] generation[0:15],order[0:15];
    reg [63:0] data[0:15];
    reg [5:0] opcode[0:15];
    reg [127:0] sequence_cursor;
    reg [3:0] active_tag;
    reg active_fence;
    reg timed;
    reg [63:0] remaining;

    reg head_valid;
    reg [3:0] head_tag;
    reg [127:0] head_order;
    always @* begin
        head_valid=0;head_tag=0;head_order=0;
        for(integer slot=0;slot<16;slot=slot+1)begin
            if(state[slot]==PENDING && (!head_valid || order[slot]<head_order))begin
                head_valid=1;head_tag=4'(slot);head_order=order[slot];
            end
        end
    end
    wire [5:0] head_opcode=opcode[head_tag];
    wire write_shape=response_error || head_opcode==LOAD ? !response_written :
        head_opcode==CAS || response_written;
    assign response_accept=response_valid && head_valid && response_tag==head_tag &&
        response_generation==generation[head_tag] && write_shape;
    wire [63:0] response_result=head_opcode==STORE ? 64'b0 : response_value;

    wire [1:0] visible[0:15];
    wire [15:0] occupied;
    wire consume=wait_success && !active_fence;
    for(genvar tag=0;tag<16;tag=tag+1)begin:slots
        assign visible[tag]=response_accept && response_tag==4'(tag) ?
            (response_error ? ERROR : SUCCESS) : state[tag];
        assign occupied[tag]=state[tag]!=FREE && !(consume && active_tag==4'(tag));
    end
    assign quiet=!(|occupied);
    assign wait_admissible=(wait_fence || occupied[wait_tag]) && !(&wait_sequence) &&
        (!wait_timed || wait_budget!=0);

    reg all_ready,has_error;
    reg [127:0] earliest_error;
    always @* begin
        all_ready=1;has_error=0;failed_tag=0;earliest_error=0;
        for(integer slot=0;slot<16;slot=slot+1)begin
            if(active_fence || active_tag==4'(slot))begin
                if(visible[slot]==PENDING)all_ready=0;
                if(visible[slot]==ERROR && (!has_error || order[slot]<earliest_error))begin
                    has_error=1;
                    failed_tag=4'(slot);
                    earliest_error=order[slot];
                end
            end
        end
    end
    wire due=waiting && (!timed || remaining==0);
    assign wait_failure=due && has_error;
    assign wait_success=due && all_ready && !has_error;
    assign wait_deadline=due && timed && !all_ready && !has_error;
    assign result_value=active_fence ? 64'b0 :
        response_accept && response_tag==active_tag ? response_result : data[active_tag];
    assign failed_generation=generation[failed_tag];

    for(genvar lane=0;lane<2;lane=lane+1)begin:allocation
        wire [3:0] tag=submit_tags[lane*4 +:4];
        wire earlier=lane==1 && submit[0];
        assign allocation_conflict[lane]=submit[lane] &&
            (occupied[tag] || (&generation[tag]) || (&sequence_cursor) ||
             (earlier && (tag==submit_tags[3:0] || sequence_cursor=={{127{1'b1}},1'b0})));
        assign submit_generations[lane*128 +:128]=generation[tag]+128'd1;
        assign submit_sequences[lane*128 +:128]=sequence_cursor+128'd1+128'(earlier);
    end
    always @(posedge clk)begin
        if(reset)begin
            waiting<=0;active_tag<=0;active_fence<=0;result_destination<=0;
            timed<=0;remaining<=0;
            irreversible<=0;
            sequence_cursor<=0;wait_sequence<=0;
            for(integer slot=0;slot<16;slot=slot+1)begin
                state[slot]<=FREE;generation[slot]<=0;order[slot]<=0;data[slot]<=0;opcode[slot]<=0;
            end
        end else begin
            if(response_accept)begin
                state[response_tag]<=response_error ? ERROR : SUCCESS;
                data[response_tag]<=response_error ? 64'b0 : response_result;
                irreversible[response_tag]<=response_written;
            end
            if(wait_success)begin
                waiting<=0;
                if(consume)begin
                    state[active_tag]<=FREE;
                    irreversible[active_tag]<=0;
                end
            end
            if(wait_start)begin
                waiting<=1;active_tag<=wait_tag;active_fence<=wait_fence;
                timed<=wait_timed;remaining<=wait_timed ? wait_budget-64'd1 : 64'b0;
                result_destination<=wait_fence ? 6'b0 : wait_destination;
                wait_sequence<=wait_sequence+128'd1;
            end else if(waiting && timed && wait_advance && remaining!=0)remaining<=remaining-64'd1;
            if(issue)begin
                for(integer lane=0;lane<2;lane=lane+1)begin
                    if(submit[lane])begin
                        state[submit_tags[lane*4 +:4]]<=PENDING;
                        generation[submit_tags[lane*4 +:4]]<=submit_generations[lane*128 +:128];
                        order[submit_tags[lane*4 +:4]]<=submit_sequences[lane*128 +:128];
                        data[submit_tags[lane*4 +:4]]<=0;
                        opcode[submit_tags[lane*4 +:4]]<=submit_opcodes[lane*6 +:6];
                        irreversible[submit_tags[lane*4 +:4]]<=0;
                        sequence_cursor<=submit_sequences[lane*128 +:128];
                    end
                end
            end
        end
    end
endmodule
