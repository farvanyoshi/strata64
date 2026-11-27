// Two leased slots share one DMA service. Each slot retains its own staging
// SRAM and generation. External events follow launch order;
// clients may consume completed tags in either order.
module strata_dma_two_tags #(
    parameter integer LOCAL_BYTES=524288,
    parameter bit ALLOW_OUTBOUND=0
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
    output wire [255:0] service_data,
    input wire command_put,progress,progress_tag,read_ready,
    input wire [127:0] progress_generation,
    input wire [63:0] progress_confirmed,reply_confirmed,
    output wire progress_accept,
    output wire [1:0] lease_writes,
    output wire read_next,offer_valid,offer_tag,
    output wire [63:0] read_address,offer_address,offer_offset,
    output wire [127:0] offer_generation,
    output wire [5:0] read_bytes,offer_bytes,external_commit_bytes,
    output wire [127:0] external_confirmed
);
    reg [127:0] issued,order[0:1];
    wire [1:0] allocated,pending,published,slot_waiting,slot_error,slot_deadline;
    wire [1:0] slot_ready,slot_bad,slot_ingress,slot_reply,slot_service,lease_conflict;
    wire [127:0] slot_generation[0:1],slot_active_generation[0:1];
    wire [63:0] slot_bad_address[0:1],slot_address[0:1];
    wire [5:0] slot_bytes[0:1];
    wire [255:0] slot_data[0:1];
    wire [1:0] allocate,slot_progress;
    wire [63:0] external_base[0:1],cursor[0:1],next_cursor[0:1];
    wire [5:0] slot_commit[0:1];
    wire [5:0] prior_service[0:1];
    wire [63:0] new_base=command_put ? command_source : command_destination;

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
    assign progress_accept=|slot_progress;
    assign external_commit_bytes=slot_commit[oldest];
    assign external_confirmed={allocated[1] ? cursor[1] : 64'b0,allocated[0] ? cursor[0] : 64'b0};
    wire [5:0] publication_budget=6'd32-external_commit_bytes;

    generate if(ALLOW_OUTBOUND)begin:outbound
        // Look through accepted events and allocation at this edge. This
        // supplies a synchronous SRAM beat at the earliest legal event,
        // including consecutive chunks and a change of oldest request.
        wire [1:0] next_pending=(pending & ~slot_reply) |
            (allocate & {2{command_bytes!=0}});
        wire next_tag=(!next_pending[0] || (next_pending[1] &&
            (allocate[0] || (!allocate[1] && order[1]<order[0]))));
        wire new_request=allocate[next_tag];
        wire [63:0] next_offset=new_request ? 64'b0 : next_cursor[next_tag];
        wire [63:0] next_left=(new_request ? command_bytes :
            lease_sizes[next_tag*64 +:64])-next_offset;
        assign read_next=(|next_pending) && (new_request ? command_put : !lease_writes[next_tag])
            && next_left!=0;
        assign read_address=(new_request ? new_base : lease_bases[next_tag*64 +:64])+next_offset;
        assign read_bytes=next_left>64'd32 ? 6'd32 : next_left[5:0];
        reg fetched_tag;
        always @(posedge clk)
            if(reset)fetched_tag<=0;
            else if(read_next)fetched_tag<=next_tag;
        wire [63:0] current_left=lease_sizes[oldest*64 +:64]-cursor[oldest];
        wire [5:0] available=6'd32-prior_service[active_wait_tag];
        assign offer_valid=read_ready && pending[oldest] && !lease_writes[oldest] &&
            oldest==fetched_tag && current_left!=0 && offer_bytes<=available;
        assign offer_tag=oldest;
        assign offer_offset=cursor[oldest];
        assign offer_address=external_base[oldest]+offer_offset;
        assign offer_generation=slot_active_generation[oldest];
        assign offer_bytes=current_left>64'd32 ? 6'd32 : current_left[5:0];
    end else begin:no_outbound
        assign read_next=0;assign read_address=0;assign read_bytes=0;
        assign offer_valid=0;assign offer_tag=0;assign offer_offset=0;
        assign offer_address=0;assign offer_generation=0;assign offer_bytes=0;
        wire unused_read_cursor = &{1'b0,read_ready,external_base[0],external_base[1],
            next_cursor[0],next_cursor[1],prior_service[0],prior_service[1]};
    end endgenerate

    for(genvar tag=0;tag<2;tag=tag+1)begin:slots
        wire [63:0] base=lease_bases[tag*64 +:64],bytes=lease_sizes[tag*64 +:64];
        wire [64:0] destination_end={1'b0,new_base}+{1'b0,command_bytes};
        assign allocate[tag]=command && command_ready && !command_bad_address && command_tag==1'(tag);
        assign lease_conflict[tag]=lease_valid[tag] && command_bytes!=0 &&
            (lease_writes[tag] || !command_put) &&
            {1'b0,new_base} < {1'b0,base}+{1'b0,bytes} && {1'b0,base}<destination_end;
        // The issue path checks the full source geometry for both linear and
        // strided commands before dispatching to a staging slot.
        strata_dma_inbound #(.LOCAL_BYTES(LOCAL_BYTES),.CHECK_SOURCE(0),.ALLOW_OUTBOUND(ALLOW_OUTBOUND)) transfer(
            .clk(clk),.reset(reset),.command(allocate[tag]),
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
            .service_bytes(slot_bytes[tag]),.service_data(slot_data[tag]),
            .command_put(command_put),.progress(progress && progress_tag==1'(tag) && oldest==1'(tag)
                && progress_generation==slot_active_generation[tag]),
            .beat_available(offer_valid && offer_tag==1'(tag)),.progress_confirmed(progress_confirmed),
            .reply_confirmed(reply_confirmed),.publication_budget(publication_budget),
            .progress_accept(slot_progress[tag]),.lease_write(lease_writes[tag]),
            .external_base(external_base[tag]),.external_offset(cursor[tag]),
            .next_external_offset(next_cursor[tag]),.external_commit_bytes(slot_commit[tag]),
            .prior_service_bytes(prior_service[tag])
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
