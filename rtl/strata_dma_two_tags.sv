// Two leased inbound slots share one publication service. Each slot retains
// its own staging SRAM and generation. Responses retire in launch order;
// clients may consume completed tags in either order.
module strata_dma_two_tags #(
    parameter integer LOCAL_BYTES=524288
) (
    input wire clk,reset,
    input wire command,command_tag,
    input wire [63:0] command_source,command_destination,command_bytes,
    output wire command_ready,command_bad_address,
    output wire [63:0] bad_address,
    output wire [127:0] command_generation,command_sequence,
    input wire ingress,ingress_tag,reply,reply_tag,reply_error,
    input wire [127:0] ingress_generation,reply_generation,
    input wire [63:0] ingress_offset,
    input wire [255:0] ingress_data,
    output wire ingress_accept,reply_accept,
    output wire [1:0] lease_valid,
    output wire [127:0] lease_bases,lease_sizes,
    output wire quiet,
    input wire wait_start,wait_tag,wait_timed,wait_advance,
    input wire [63:0] wait_budget,
    output wire wait_admissible,waiting,wait_error,wait_deadline,publish,
    output reg active_wait_tag,
    output wire [127:0] active_generation,
    output wire service_valid,
    output wire [63:0] service_base,service_address,
    output wire [5:0] service_bytes,
    output wire [255:0] service_data
);
    reg [127:0] issued,order[0:1];
    wire [1:0] allocated,pending,published,slot_waiting,slot_error,slot_deadline;
    wire [1:0] slot_ready,slot_bad,slot_ingress,slot_reply,slot_service,lease_conflict;
    wire [127:0] slot_generation[0:1],slot_active_generation[0:1];
    wire [63:0] slot_bad_address[0:1],slot_address[0:1];
    wire [5:0] slot_bytes[0:1];
    wire [255:0] slot_data[0:1];

    // A successful response or a terminal error ends external pending state.
    // Its tag remains occupied until the matching wait consumes it.
    wire oldest=(!pending[0] || (pending[1] && order[1]<order[0]));
    assign command_ready=slot_ready[command_tag] && !(|lease_conflict) && !(&issued);
    assign command_bad_address=slot_bad[command_tag];
    assign bad_address=slot_bad_address[command_tag];
    assign command_sequence=issued+128'd1;
    assign command_generation=slot_generation[command_tag];
    assign ingress_accept=|slot_ingress;
    assign reply_accept=|slot_reply;
    assign waiting=slot_waiting[active_wait_tag];
    assign wait_error=slot_error[active_wait_tag];
    assign wait_deadline=slot_deadline[active_wait_tag];
    assign publish=published[active_wait_tag];
    assign wait_admissible=allocated[wait_tag] && !published[wait_tag];
    assign quiet=(allocated & ~published)==0;
    assign active_generation=slot_active_generation[active_wait_tag];
    assign service_valid=slot_service[active_wait_tag];
    assign service_base=lease_bases[active_wait_tag*64 +:64];
    assign service_address=slot_address[active_wait_tag];
    assign service_bytes=slot_bytes[active_wait_tag];
    assign service_data=slot_data[active_wait_tag];

    for(genvar tag=0;tag<2;tag=tag+1)begin:slots
        wire [63:0] base=lease_bases[tag*64 +:64],bytes=lease_sizes[tag*64 +:64];
        wire [64:0] destination_end={1'b0,command_destination}+{1'b0,command_bytes};
        assign lease_conflict[tag]=lease_valid[tag] && command_bytes!=0 &&
            {1'b0,command_destination} < {1'b0,base}+{1'b0,bytes} && {1'b0,base}<destination_end;
        // The issue path checks the full source geometry for both linear and
        // strided commands before dispatching to a staging slot.
        strata_dma_inbound #(.LOCAL_BYTES(LOCAL_BYTES),.CHECK_SOURCE(0)) transfer(
            .clk(clk),.reset(reset),.command(command && command_ready && command_tag==1'(tag)),
            .command_source(command_source),.command_destination(command_destination),.command_bytes(command_bytes),
            .command_ready(slot_ready[tag]),.command_bad_address(slot_bad[tag]),
            .bad_address(slot_bad_address[tag]),.command_generation(slot_generation[tag]),
            .active_generation(slot_active_generation[tag]),
            .ingress(ingress && ingress_tag==1'(tag)),
            .reply(reply && reply_tag==1'(tag) && oldest==1'(tag)),.reply_error(reply_error),
            .ingress_generation(ingress_generation),.reply_generation(reply_generation),
            .ingress_offset(ingress_offset),.ingress_data(ingress_data),
            .ingress_accept(slot_ingress[tag]),.reply_accept(slot_reply[tag]),
            .allocated(allocated[tag]),.pending(pending[tag]),.lease_valid(lease_valid[tag]),
            .lease_base(lease_bases[tag*64 +:64]),.lease_bytes(lease_sizes[tag*64 +:64]),
            .wait_start(wait_start && wait_tag==1'(tag)),.wait_timed(wait_timed),
            .wait_advance(wait_advance),.wait_budget(wait_budget),.waiting(slot_waiting[tag]),
            .wait_error(slot_error[tag]),.wait_deadline(slot_deadline[tag]),.publish(published[tag]),
            .service_valid(slot_service[tag]),.service_address(slot_address[tag]),
            .service_bytes(slot_bytes[tag]),.service_data(slot_data[tag])
        );
    end
    always @(posedge clk)begin
        if(reset)begin
            issued<=0;order[0]<=0;order[1]<=0;active_wait_tag<=0;
        end else begin
            if(command && command_ready && !command_bad_address)begin
                issued<=command_sequence;order[command_tag]<=command_sequence;
            end
            if(wait_start && wait_admissible)active_wait_tag<=wait_tag;
        end
    end
endmodule
