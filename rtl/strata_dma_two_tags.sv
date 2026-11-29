// Two leased slots share one DMA service. Each slot retains its own payload
// SRAM and generation and can target either local or instruction staging.
// External events follow launch order;
// clients may consume completed tags in either order.
module strata_dma_two_tags #(
    parameter integer LOCAL_BYTES=524288,
    parameter bit ALLOW_OUTBOUND=0,
    parameter bit ALLOW_LIST=0,
    parameter integer STAGE_BYTES=0
) (
    input wire clk,reset,
    input wire command,command_tag,
    input wire [63:0] command_source,command_destination,command_bytes,
    output wire command_ready,command_bad_address,command_stage_conflict,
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
    input wire command_stage,
    output wire service_stage,
    output wire [63:0] service_source,service_extent,
    input wire command_put,command_copy,progress,progress_tag,read_ready,
    input wire [127:0] progress_generation,
    input wire [63:0] progress_confirmed,reply_confirmed,
    output wire progress_accept,
    output wire [1:0] lease_writes,
    output wire read_next,offer_valid,offer_tag,
    output wire [63:0] read_address,offer_address,offer_offset,
    output wire [127:0] offer_generation,
    output wire [5:0] read_bytes,offer_bytes,external_commit_bytes,
    output wire offer_copy,
    output wire [63:0] offer_source,
    output wire [127:0] external_confirmed,
    input wire command_list,
    input wire [63:0] command_rows,command_width,command_list_bytes,
    output wire [1:0] list_leases,
    output wire [127:0] list_bases,list_sizes,
    input wire list_read_ready,
    input wire [63:0] list_read_data,
    output wire list_read_next,
    output wire [63:0] list_read_address,
    input wire list_ack,list_ack_tag,
    input wire [127:0] list_ack_generation,
    input wire [63:0] list_ack_index,
    output wire list_ack_accept,list_offer_valid,list_offer_tag,list_offer_bad,
    output wire [127:0] list_offer_generation,
    output wire [63:0] list_offer_index,list_offer_address,
    output wire [127:0] external_confirmed_blocks
);
    reg [127:0] issued,order[0:1];
    wire [1:0] allocated,pending,published,slot_waiting,slot_error,slot_deadline;
    wire [1:0] slot_ready,slot_bad,slot_ingress,slot_reply,slot_service,lease_conflict;
    wire [127:0] slot_generation[0:1],slot_active_generation[0:1];
    wire [63:0] slot_bad_address[0:1],slot_address[0:1];
    wire [5:0] slot_bytes[0:1];
    wire [255:0] slot_data[0:1];
    wire [1:0] allocate,slot_progress;
    wire [1:0] copy_slots;
    wire [1:0] staging_slots,stage_leases;
    wire [63:0] payload_base[0:1],payload_size[0:1],stage_source[0:1];
    wire [63:0] external_base[0:1],cursor[0:1],next_cursor[0:1];
    wire [5:0] slot_commit[0:1];
    wire [5:0] prior_service[0:1];
    wire outbound_command=command_put && !command_stage;
    wire global_command=command_copy && !command_stage;
    wire list_command=command_list && !command_stage;
    wire [63:0] new_base=outbound_command && !list_command ? command_source : command_destination;

    // A successful response or a terminal error ends external pending state.
    // Its tag remains occupied until the matching wait consumes it.
    wire oldest=(!pending[0] || (pending[1] && order[1]<order[0]));
    assign command_ready=slot_ready[command_tag] && !(|lease_conflict) && !(&issued);
    assign command_stage_conflict=command_stage && (|lease_conflict);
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
    assign service_base=payload_base[active_wait_tag];
    assign service_address=slot_address[active_wait_tag];
    assign service_bytes=slot_bytes[active_wait_tag];
    assign service_data=slot_data[active_wait_tag];
    // A zero-byte staging allocation still publishes its own tag. Until that
    // edge, the metadata belongs to the active wait even when service is idle.
    assign service_stage=waiting && staging_slots[active_wait_tag];
    assign service_source=service_stage ? stage_source[active_wait_tag] : 64'b0;
    assign service_extent=service_stage ? payload_size[active_wait_tag] : 64'b0;
    assign progress_accept=|slot_progress;
    assign external_commit_bytes=slot_commit[oldest];
    assign external_confirmed={allocated[1] ? cursor[1] : 64'b0,allocated[0] ? cursor[0] : 64'b0};
    wire [5:0] publication_budget=6'd32-(copy_slots[oldest] ? 6'b0 : external_commit_bytes);
    wire [1:0] next_pending=(pending & ~slot_reply) |
        (allocate & {2{command_bytes!=0}});
    wire next_tag=(!next_pending[0] || (next_pending[1] &&
        (allocate[0] || (!allocate[1] && order[1]<order[0]))));
    wire new_request=allocate[next_tag];
    wire [1:0] listed;
    wire gather_done,gather_bad,scatter_bad;
    wire [5:0] scatter_chunk,next_scatter_chunk;
    wire [63:0] scatter_address;

    generate if(ALLOW_LIST)begin:lists
        strata_dma_lists descriptors(
            .clk(clk),.reset(reset),.allocate(allocate),.payload_leases(lease_valid),
            .live(allocated),.pending(pending),.payload_writes(lease_writes),
            .command_list(list_command),.command_base(command_source),.command_bytes(command_list_bytes),
            .command_rows(command_rows),.command_width(command_width),
            .current_tag(oldest),.next_tag(next_tag),.next_pending(|next_pending),
            .generations({slot_active_generation[1],slot_active_generation[0]}),
            .committed_bytes({slot_commit[1],slot_commit[0]}),
            .read_ready(list_read_ready),.read_data(list_read_data),
            .ack(list_ack),.ack_tag(list_ack_tag),.ack_generation(list_ack_generation),
            .ack_index(list_ack_index),.ack_accept(list_ack_accept),.read_next(list_read_next),
            .read_address(list_read_address),.offer_valid(list_offer_valid),.offer_tag(list_offer_tag),
            .offer_bad(list_offer_bad),.offer_generation(list_offer_generation),
            .offer_index(list_offer_index),.offer_address(list_offer_address),.listed(listed),
            .descriptor_leases(list_leases),.descriptor_bases(list_bases),.descriptor_sizes(list_sizes),
            .gather_done(gather_done),.gather_bad(gather_bad),.scatter_bad(scatter_bad),
            .scatter_chunk(scatter_chunk),.next_scatter_chunk(next_scatter_chunk),
            .scatter_address(scatter_address),.completed_blocks(external_confirmed_blocks)
        );
    end else begin:no_lists
        assign listed=0;assign list_leases=0;assign list_bases=0;assign list_sizes=0;
        assign gather_done=0;assign gather_bad=0;
        assign list_ack_accept=0;assign list_read_next=0;assign list_read_address=0;
        assign list_offer_valid=0;assign list_offer_tag=0;assign list_offer_bad=0;
        assign list_offer_generation=0;assign list_offer_index=0;assign list_offer_address=0;
        assign scatter_bad=0;assign scatter_chunk=0;assign next_scatter_chunk=0;assign scatter_address=0;
        assign external_confirmed_blocks=0;
        wire unused_list_controls = &{1'b0,command_rows,command_width,list_read_ready,list_read_data,
            list_ack,list_ack_tag,list_ack_generation,list_ack_index};
    end endgenerate

    generate if(ALLOW_OUTBOUND)begin:outbound
        // Look through accepted events and allocation at this edge. This
        // supplies a synchronous SRAM beat at the earliest legal event,
        // including consecutive chunks and a change of oldest request.
        wire [63:0] next_offset=new_request ? 64'b0 : next_cursor[next_tag];
        wire [63:0] next_left=(new_request ? command_bytes : payload_size[next_tag])-next_offset;
        wire next_listed=new_request ? list_command : listed[next_tag];
        assign read_next=(|next_pending) && (new_request ? outbound_command : !lease_writes[next_tag])
            && !(new_request ? global_command : copy_slots[next_tag]) && read_bytes!=0;
        assign read_address=(new_request ? new_base : payload_base[next_tag])+next_offset;
        assign read_bytes=next_listed ? next_scatter_chunk :
            (next_left>64'd32 ? 6'd32 : next_left[5:0]);
        reg fetched_tag;
        always @(posedge clk)
            if(reset)fetched_tag<=0;
            else if(read_next)fetched_tag<=next_tag;
        wire [63:0] current_left=payload_size[oldest]-cursor[oldest];
        wire [5:0] available=6'd32-prior_service[active_wait_tag];
        assign offer_copy=copy_slots[oldest];
        assign offer_source=offer_copy ? payload_base[oldest]+offer_offset : 64'b0;
        wire service_ready=offer_copy || (read_ready && oldest==fetched_tag && offer_bytes<=available);
        assign offer_valid=service_ready && pending[oldest] && !lease_writes[oldest] && offer_bytes!=0 &&
            (!listed[oldest] || (list_offer_valid && !scatter_bad));
        assign offer_tag=oldest;
        assign offer_offset=cursor[oldest];
        assign offer_address=listed[oldest] ? scatter_address : external_base[oldest]+offer_offset;
        assign offer_generation=slot_active_generation[oldest];
        assign offer_bytes=listed[oldest] ? scatter_chunk :
            (current_left>64'd32 ? 6'd32 : current_left[5:0]);
    end else begin:no_outbound
        assign read_next=0;assign read_address=0;assign read_bytes=0;
        assign offer_valid=0;assign offer_tag=0;assign offer_offset=0;
        assign offer_address=0;assign offer_generation=0;assign offer_bytes=0;
        assign offer_copy=0;assign offer_source=0;
        wire unused_read_cursor = &{1'b0,read_ready,external_base[0],external_base[1],
            next_cursor[0],next_cursor[1],prior_service[0],prior_service[1],new_request,next_pending,
            scatter_address,next_scatter_chunk};
    end endgenerate

    for(genvar tag=0;tag<2;tag=tag+1)begin:slots
        wire [63:0] base=payload_base[tag],bytes=payload_size[tag];
        assign lease_bases[tag*64 +:64]=staging_slots[tag] ? 64'b0 : base;
        assign lease_sizes[tag*64 +:64]=staging_slots[tag] ? 64'b0 : bytes;
        wire [64:0] destination_end={1'b0,new_base}+{1'b0,command_bytes};
        wire [63:0] list_base=list_bases[tag*64 +:64],list_size=list_sizes[tag*64 +:64];
        wire list_hits_payload=list_command && command_list_bytes!=0 && lease_valid[tag] && lease_writes[tag] &&
            {1'b0,command_source}<{1'b0,base}+{1'b0,bytes} &&
            {1'b0,base}<{1'b0,command_source}+{1'b0,command_list_bytes};
        wire payload_hits_list=list_leases[tag] && command_bytes!=0 &&
            !command_stage && !outbound_command && !global_command &&
            {1'b0,new_base}<{1'b0,list_base}+{1'b0,list_size} && {1'b0,list_base}<destination_end;
        assign allocate[tag]=command && command_ready && !command_bad_address && command_tag==1'(tag);
        wire same_space=command_stage ? stage_leases[tag] : lease_valid[tag] && !global_command;
        wire payload_hits_payload=same_space && command_bytes!=0 &&
            (lease_writes[tag] || !outbound_command) &&
            {1'b0,new_base} < {1'b0,base}+{1'b0,bytes} && {1'b0,base}<destination_end;
        assign lease_conflict[tag]=payload_hits_payload || payload_hits_list || list_hits_payload;
        wire gather=listed[tag] && lease_writes[tag];
        // No inbound byte becomes visible on an error response.
        wire reply_gate=reply_error ? (!lease_writes[tag] || reply_confirmed==0) :
            (!gather || gather_done || gather_bad);
        wire current_scatter=oldest==1'(tag) && listed[tag] && !lease_writes[tag];
        // The issue path checks the full request geometry. Each slot also
        // checks the capacity of the payload's destination space.
        strata_dma_inbound #(
            .LOCAL_BYTES(LOCAL_BYTES),.CHECK_SOURCE(0),.ALLOW_OUTBOUND(ALLOW_OUTBOUND),.STAGE_BYTES(STAGE_BYTES)
        ) transfer(
            .clk(clk),.reset(reset),.command(allocate[tag]),
            .command_source(list_command ? command_destination : command_source),
            .command_destination(command_destination),.command_bytes(command_bytes),
            .command_ready(slot_ready[tag]),.command_bad_address(slot_bad[tag]),
            .bad_address(slot_bad_address[tag]),.command_generation(slot_generation[tag]),
            .active_generation(slot_active_generation[tag]),
            .ingress(ingress && ingress_tag==1'(tag)),
            .reply(reply && reply_tag==1'(tag) && oldest==1'(tag) && reply_gate),
            .reply_error(reply_error || (gather && gather_bad)),
            .ingress_generation(ingress_generation),.reply_generation(reply_generation),
            .ingress_offset(ingress_offset),.ingress_data(ingress_data),
            .ingress_accept(slot_ingress[tag]),.reply_accept(slot_reply[tag]),
            .allocated(allocated[tag]),.pending(pending[tag]),.lease_valid(lease_valid[tag]),
            .stage_lease_valid(stage_leases[tag]),.lease_base(payload_base[tag]),.lease_bytes(payload_size[tag]),
            .wait_start(wait_start && wait_tag==1'(tag)),.wait_timed(wait_timed),
            .wait_advance(wait_advance),.wait_budget(wait_budget),.waiting(slot_waiting[tag]),
            .wait_error(slot_error[tag]),.wait_deadline(slot_deadline[tag]),.publish(published[tag]),
            .service_valid(slot_service[tag]),.service_address(slot_address[tag]),
            .service_bytes(slot_bytes[tag]),.service_data(slot_data[tag]),
            .command_stage(command_stage),.staging(staging_slots[tag]),.stage_source(stage_source[tag]),
            .command_put(outbound_command),.command_copy(global_command),.external_only(copy_slots[tag]),
            .progress(progress && progress_tag==1'(tag) && oldest==1'(tag)
                && progress_generation==slot_active_generation[tag]),
            .beat_available(offer_valid && offer_tag==1'(tag)),.progress_confirmed(progress_confirmed),
            .reply_confirmed(reply_confirmed),.publication_budget(publication_budget),
            .outbound_limit(current_scatter ? scatter_chunk : 6'd32),
            .outbound_bad_target(current_scatter && scatter_bad),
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
