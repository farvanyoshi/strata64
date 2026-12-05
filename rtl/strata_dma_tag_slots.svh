// Common two-tag allocation, ordering, lease, and service logic.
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
    wire [1:0] cache_slots,cache_wb_valid,cache_wb_offer,cache_fetch,cache_cleared,cache_installed;
    wire [ENTRY_BITS-1:0] cache_wb_entry[0:1],cache_fill_entry[0:1];
    wire [9:0] cache_wb_offset[0:1];
    wire [63:0] cache_wb_local[0:1],cache_wb_remote[0:1];
    wire [1:0] cache_wb_next_valid;
    wire [ENTRY_BITS-1:0] cache_wb_next_entry[0:1];
    wire [9:0] cache_wb_next_offset[0:1];
    wire [63:0] cache_wb_next_address[0:1];
    wire [63:0] cache_fill_local[0:1],cache_fill_source[0:1];
    wire [10:0] cache_fill_size[0:1];
    wire [5:0] cache_wb_bytes[0:1];
    wire cache_command=ALLOW_CACHE && command_cache;
    wire stage_command=command_stage && !cache_command;
    wire outbound_command=command_put && !stage_command && !cache_command;
    wire global_command=command_copy && !stage_command && !cache_command;
    wire list_command=command_list && !stage_command && !cache_command;
    wire [63:0] command_local_base=outbound_command && !list_command ? command_source : command_destination;
    wire [63:0] new_base=cache_command ? cache_lease_base : command_local_base;
    wire [63:0] new_bytes=cache_command ? cache_lease_bytes : command_bytes;
    wire new_write=cache_command ? cache_kind!=2'd2 : !outbound_command;
    assign cache_requires_fabric=cache_command &&
        (cache_kind==2'd1 || (cache_kind==2'd2 && (|cache_dirty_entries)));

    // A successful response or a terminal error ends external pending state.
    // Its tag remains occupied until the matching wait consumes it.
    wire oldest=(!pending[0] || (pending[1] && order[1]<order[0]));
    assign command_ready=slot_ready[command_tag] && !(|lease_conflict) && !(&issued);
    assign command_stage_conflict=stage_command && (|lease_conflict);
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
    assign wait_admissible=allocated[wait_tag] && !published[wait_tag] &&
        (!ALLOW_CACHE || !waiting || publish);
    assign quiet=(allocated & ~published)==0;
    assign active_generation=slot_active_generation[active_wait_tag];
    assign service_valid=slot_service[active_wait_tag];
    assign service_base=service_cache ? cache_fill_local[active_wait_tag] : payload_base[active_wait_tag];
    assign service_address=slot_address[active_wait_tag];
    assign service_bytes=slot_bytes[active_wait_tag];
    assign service_data=slot_data[active_wait_tag];
    // A zero-byte staging allocation still publishes its own tag. Until that
    // edge, the metadata belongs to the active wait even when service is idle.
    assign service_stage=waiting && staging_slots[active_wait_tag];
    assign service_cache=waiting && cache_slots[active_wait_tag] && cache_fill_size[active_wait_tag]!=0;
    assign service_source=service_stage ? stage_source[active_wait_tag] :
        service_cache ? cache_fill_source[active_wait_tag] : 64'b0;
    assign service_extent=service_stage ? payload_size[active_wait_tag] :
        service_cache ? 64'(cache_fill_size[active_wait_tag]) : 64'b0;
    assign cache_publish=cache_installed[active_wait_tag];
    assign cache_publish_entry=cache_fill_entry[active_wait_tag];
    assign cache_fetch_valid=cache_slots[oldest] && cache_fetch[oldest];
    assign cache_fetch_source=cache_fetch_valid ? cache_fill_source[oldest] : 64'b0;
    assign cache_fetch_extent=cache_fetch_valid ? cache_fill_size[oldest] : 11'b0;
    assign cache_read_valid=cache_slots[oldest] && cache_wb_valid[oldest];
    assign cache_read_entry=cache_wb_entry[oldest];
    assign cache_read_address=cache_wb_local[oldest];
    assign cache_read_offset=cache_wb_offset[oldest];
    assign cache_clear_dirty=cache_cleared[oldest];

    assign progress_accept=|slot_progress;
    assign external_commit_bytes=slot_commit[oldest];
    assign external_confirmed={allocated[1] ? cursor[1] : 64'b0,allocated[0] ? cursor[0] : 64'b0};
    wire [5:0] publication_budget=6'd32-(copy_slots[oldest] ? 6'b0 : external_commit_bytes);
    wire [5:0] available=6'd32-prior_service[active_wait_tag];
    wire command_pending=cache_command ? cache_requires_fabric : command_bytes!=0;
    wire [1:0] next_pending=(pending & ~slot_reply) |
        (allocate & {2{command_pending}});
    wire next_tag=(!next_pending[0] || (next_pending[1] &&
        (allocate[0] || (!allocate[1] && order[1]<order[0]))));
    wire new_request=allocate[next_tag];
    generate if(ALLOW_CACHE)begin:cache_reads
        wire dirty_present;
        wire [ENTRY_BITS-1:0] first_dirty,unused_second;
        wire unused_multiple;
        strata_sc_dirty_order #(.ENTRIES(CACHE_ENTRIES)) first_dirty_line(
            .dirty(cache_dirty_entries),.present(dirty_present),.multiple(unused_multiple),
            .first(first_dirty),.second(unused_second)
        );
        wire flush=cache_kind==2'd2;
        wire new_writeback=cache_command && (flush ? dirty_present :
            cache_kind==2'd1 && cache_victim_dirty);
        wire [63:0] first_address=command_destination+(flush ? (64'(first_dirty)<<cache_line_shift) : 64'b0);
        assign cache_read_next_valid=(|next_pending) && (new_request ? new_writeback :
            cache_slots[next_tag] && cache_wb_next_valid[next_tag]);
        assign cache_read_next_tag=cache_read_next_valid && next_tag;
        assign cache_read_next_generation=cache_read_next_valid ?
            (new_request ? slot_generation[next_tag] : slot_active_generation[next_tag]) : 0;
        assign cache_read_next_entry=cache_read_next_valid ?
            (new_request ? (flush ? first_dirty : cache_victim_entry) : cache_wb_next_entry[next_tag]) : 0;
        assign cache_read_next_address=cache_read_next_valid ?
            (new_request ? first_address : cache_wb_next_address[next_tag]) : 0;
        assign cache_read_next_offset=cache_read_next_valid && !new_request ? cache_wb_next_offset[next_tag] : 0;
    end else begin:no_cache_reads
        assign cache_read_next_valid=0;assign cache_read_next_tag=0;assign cache_read_next_generation=0;
        assign cache_read_next_entry=0;assign cache_read_next_address=0;assign cache_read_next_offset=0;
        wire unused_cache_read_ahead=&{1'b0,cache_wb_next_valid,cache_wb_next_entry[0],cache_wb_next_entry[1],
            cache_wb_next_offset[0],cache_wb_next_offset[1],cache_wb_next_address[0],cache_wb_next_address[1]};
    end endgenerate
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
        wire next_cache=new_request ? cache_command : cache_slots[next_tag];
        assign read_next=(|next_pending) && (new_request ? outbound_command : !lease_writes[next_tag])
            && !next_cache && !(new_request ? global_command : copy_slots[next_tag]) && read_bytes!=0;
        assign read_address=(new_request ? command_local_base : payload_base[next_tag])+next_offset;
        assign read_bytes=next_cache ? 6'b0 :
            next_listed ? next_scatter_chunk : (next_left>64'd32 ? 6'd32 : next_left[5:0]);
        reg fetched_tag;
        always @(posedge clk)
            if(reset)fetched_tag<=0;
            else if(read_next)fetched_tag<=next_tag;
        wire [63:0] current_left=payload_size[oldest]-cursor[oldest];
        assign offer_cache=cache_read_valid;
        assign offer_copy=copy_slots[oldest];
        assign offer_source=offer_copy ? payload_base[oldest]+offer_offset : 64'b0;
        wire service_ready=offer_copy || (read_ready && oldest==fetched_tag && offer_bytes<=available);
        assign offer_valid=cache_slots[oldest] ? cache_wb_offer[oldest] :
            service_ready && pending[oldest] && !lease_writes[oldest] && offer_bytes!=0 &&
                (!listed[oldest] || (list_offer_valid && !scatter_bad));
        assign offer_tag=oldest;
        assign offer_offset=cursor[oldest];
        assign offer_address=offer_cache ? (cache_fill_size[oldest]!=0 ? cache_wb_remote[oldest] :
            cache_read_backing+64'(cache_wb_offset[oldest])) :
            listed[oldest] ? scatter_address : external_base[oldest]+offer_offset;
        assign offer_generation=slot_active_generation[oldest];
        assign offer_bytes=cache_slots[oldest] ? cache_wb_bytes[oldest] :
            listed[oldest] ? scatter_chunk : (current_left>64'd32 ? 6'd32 : current_left[5:0]);
    end else begin:no_outbound
        assign read_next=0;assign read_address=0;assign read_bytes=0;
        assign offer_valid=0;assign offer_tag=0;assign offer_offset=0;
        assign offer_address=0;assign offer_generation=0;assign offer_bytes=0;
        assign offer_copy=0;assign offer_source=0;assign offer_cache=0;
        wire unused_read_cursor = &{1'b0,read_ready,external_base[0],external_base[1],
            next_cursor[0],next_cursor[1],available,cache_read_backing,new_request,next_pending,
            cache_wb_remote[0],cache_wb_remote[1],cache_wb_bytes[0],cache_wb_bytes[1],
            cache_wb_offer,scatter_address,next_scatter_chunk};
    end endgenerate

    for(genvar tag=0;tag<2;tag=tag+1)begin:slots
        wire [63:0] base=payload_base[tag],bytes=payload_size[tag];
        assign lease_bases[tag*64 +:64]=staging_slots[tag] ? 64'b0 : base;
        assign lease_sizes[tag*64 +:64]=staging_slots[tag] ? 64'b0 : bytes;
        wire [64:0] destination_end={1'b0,new_base}+{1'b0,new_bytes};
        wire [63:0] list_base=list_bases[tag*64 +:64],list_size=list_sizes[tag*64 +:64];
        wire list_hits_payload=list_command && command_list_bytes!=0 && lease_valid[tag] && lease_writes[tag] &&
            {1'b0,command_source}<{1'b0,base}+{1'b0,bytes} &&
            {1'b0,base}<{1'b0,command_source}+{1'b0,command_list_bytes};
        wire payload_hits_list=list_leases[tag] && new_bytes!=0 &&
            !stage_command && new_write && !global_command &&
            {1'b0,new_base}<{1'b0,list_base}+{1'b0,list_size} && {1'b0,list_base}<destination_end;
        assign allocate[tag]=command && command_ready && !command_bad_address && command_tag==1'(tag);
        wire same_space=stage_command ? stage_leases[tag] : lease_valid[tag] && !global_command;
        wire payload_hits_payload=same_space && new_bytes!=0 &&
            (lease_writes[tag] || new_write || (cache_command && cache_slots[tag])) &&
            {1'b0,new_base} < {1'b0,base}+{1'b0,bytes} && {1'b0,base}<destination_end;
        assign lease_conflict[tag]=payload_hits_payload || payload_hits_list || list_hits_payload;
        wire gather=listed[tag] && lease_writes[tag];
        // No inbound byte becomes visible on an error response.
        wire reply_gate=reply_error ? (!lease_writes[tag] || reply_confirmed==0) :
            (!gather || gather_done || gather_bad);
        wire current_scatter=oldest==1'(tag) && listed[tag] && !lease_writes[tag];
        wire ingress_match=ingress && ingress_tag==1'(tag) && ingress_generation==slot_active_generation[tag];
        wire reply_match=reply && reply_tag==1'(tag) && oldest==1'(tag) &&
            reply_generation==slot_active_generation[tag];
        wire progress_match=progress && progress_tag==1'(tag) && oldest==1'(tag) &&
            progress_generation==slot_active_generation[tag];
        wire wait_match=wait_start && wait_tag==1'(tag) && (!ALLOW_CACHE || wait_admissible);

        wire normal_ready,normal_bad,normal_ingress,normal_reply,normal_progress;
        wire normal_allocated,normal_pending,normal_lease,normal_waiting,normal_error,normal_deadline;
        wire normal_publish,normal_service,normal_write;
        wire normal_stage,normal_stage_lease,normal_copy;
        wire [127:0] normal_generation,normal_active_generation;
        wire [63:0] normal_bad_address,normal_base,normal_size,normal_address;
        wire [63:0] normal_cursor,normal_next_cursor;
        wire [5:0] normal_bytes,normal_committed,normal_demand;
        wire [255:0] normal_data;
        assign stage_leases[tag]=normal_stage_lease && !cache_slots[tag];
        assign staging_slots[tag]=normal_stage && !cache_slots[tag];
        assign copy_slots[tag]=normal_copy && !cache_slots[tag];

        // The issue path checks the full request geometry. Each slot also
        // checks the capacity of the payload's destination space.
        strata_dma_inbound #(
            .LOCAL_BYTES(LOCAL_BYTES),.CHECK_SOURCE(0),.ALLOW_OUTBOUND(ALLOW_OUTBOUND),.STAGE_BYTES(STAGE_BYTES)
        ) transfer(
            .clk(clk),.reset(reset),.command(allocate[tag] && !cache_command),
            .command_source(list_command ? command_destination : command_source),
            .command_destination(command_destination),.command_bytes(command_bytes),
            .command_ready(normal_ready),.command_bad_address(normal_bad),
            .bad_address(normal_bad_address),.command_generation(normal_generation),
            .active_generation(normal_active_generation),
            .ingress(ingress_match && !cache_slots[tag]),
            .reply(reply_match && reply_gate && !cache_slots[tag]),
            .reply_error(reply_error || (gather && gather_bad)),
            .ingress_generation(normal_active_generation),.reply_generation(normal_active_generation),
            .ingress_offset(ingress_offset),.ingress_data(ingress_data),
            .ingress_accept(normal_ingress),.reply_accept(normal_reply),
            .allocated(normal_allocated),.pending(normal_pending),.lease_valid(normal_lease),
            .stage_lease_valid(normal_stage_lease),.lease_base(normal_base),.lease_bytes(normal_size),
            .wait_start(wait_match && !cache_slots[tag]),.wait_timed(wait_timed),
            .wait_advance(wait_advance),.wait_budget(wait_budget),.waiting(normal_waiting),
            .wait_error(normal_error),.wait_deadline(normal_deadline),.publish(normal_publish),
            .service_valid(normal_service),.service_address(normal_address),
            .service_bytes(normal_bytes),.service_data(normal_data),
            .command_stage(stage_command),.staging(normal_stage),.stage_source(stage_source[tag]),
            .command_put(outbound_command),.command_copy(global_command),.external_only(normal_copy),
            .progress(progress_match && !cache_slots[tag]),
            .beat_available(offer_valid && offer_tag==1'(tag)),.progress_confirmed(progress_confirmed),
            .reply_confirmed(reply_confirmed),.publication_budget(publication_budget),
            .outbound_limit(current_scatter ? scatter_chunk : 6'd32),
            .outbound_bad_target(current_scatter && scatter_bad),
            .progress_accept(normal_progress),.lease_write(normal_write),
            .external_base(external_base[tag]),.external_offset(normal_cursor),
            .next_external_offset(normal_next_cursor),.external_commit_bytes(normal_committed),
            .prior_service_bytes(normal_demand)
        );

        if(ALLOW_CACHE)begin:cache_tag
            reg selected_cache,cache_write;
            reg [127:0] generation;
            reg [63:0] lease_base,lease_bytes;
            wire cache_ready,cache_allocated,cache_pending,cache_ingress,cache_reply,cache_progress;
            wire cache_waiting,cache_live,cache_wait_ready,cache_wait_failure;
            wire cache_success,cache_error,cache_deadline,cache_consumed;
            wire cache_slice;
            wire [63:0] cache_slice_address,cache_confirmed,cache_confirmed_after;
            wire [255:0] cache_slice_data;
            wire [5:0] cache_committed,cache_demand;
            wire [5:0] unused_used_service;
            wire unused_start_accept,unused_terminal,unused_failed,unused_discard;
            wire cache_bad=cache_lease_bytes==0 || destination_end>65'(LOCAL_BYTES);

            always @(posedge clk)begin
                if(reset)begin
                    generation<=0;selected_cache<=0;cache_write<=0;lease_base<=0;lease_bytes<=0;
                end else if(allocate[tag])begin
                    generation<=slot_generation[tag];
                    selected_cache<=cache_command;
                    cache_write<=new_write;
                    lease_base<=new_base;
                    lease_bytes<=new_bytes;
                end
            end

            assign cache_slots[tag]=selected_cache;
            assign slot_generation[tag]=generation+128'd1;
            assign slot_active_generation[tag]=generation;
            assign slot_ready[tag]=(!allocated[tag] || published[tag]) && !(&generation) &&
                (cache_command ? cache_ready : normal_ready);
            assign slot_bad[tag]=cache_command ? cache_bad : normal_bad;
            assign slot_bad_address[tag]=cache_command ? cache_lease_base : normal_bad_address;
            assign allocated[tag]=selected_cache ? cache_allocated : normal_allocated;
            assign pending[tag]=selected_cache ? cache_pending : normal_pending;
            assign slot_ingress[tag]=selected_cache ? cache_ingress : normal_ingress;
            assign slot_reply[tag]=selected_cache ? cache_reply : normal_reply;
            assign slot_progress[tag]=selected_cache ? cache_progress : normal_progress;
            assign slot_commit[tag]=selected_cache ? cache_committed : normal_committed;
            assign payload_base[tag]=selected_cache ? lease_base : normal_base;
            assign payload_size[tag]=selected_cache ? lease_bytes : normal_size;
            assign lease_valid[tag]=selected_cache ? cache_allocated && !cache_consumed : normal_lease;
            assign lease_writes[tag]=selected_cache ? cache_write : normal_write;
            assign cursor[tag]=selected_cache ? cache_confirmed : normal_cursor;
            assign next_cursor[tag]=selected_cache ? cache_confirmed_after : normal_next_cursor;
            assign slot_waiting[tag]=selected_cache ? cache_waiting : normal_waiting;
            assign slot_error[tag]=selected_cache ? cache_error : normal_error;
            assign slot_deadline[tag]=selected_cache ? cache_deadline : normal_deadline;
            assign published[tag]=selected_cache ? cache_consumed : normal_publish;
            assign slot_service[tag]=selected_cache ? cache_slice : normal_service;
            assign slot_address[tag]=selected_cache ? cache_slice_address : normal_address;
            assign slot_bytes[tag]=selected_cache ? (cache_slice ? 6'd32 : 6'b0) : normal_bytes;
            assign slot_data[tag]=selected_cache ? cache_slice_data : normal_data;
            assign prior_service[tag]=selected_cache ? cache_demand : normal_demand;
            wire unused_normal_generation=&{1'b0,normal_generation};

            strata_dma_wait consumer(
                .clk(clk),.reset(reset),.start(wait_match && selected_cache && cache_allocated),
                .timed_mode(wait_timed),.advance(wait_advance),.budget(wait_budget),
                .ready(cache_wait_ready),.error(cache_wait_failure),
                .waiting(cache_waiting),.live(cache_live),.publish(cache_success),
                .wait_error(cache_error),.deadline(cache_deadline)
            );
            strata_sc_transaction #(.ENTRIES(CACHE_ENTRIES)) cache(
                .clk(clk),.reset(reset),.start(allocate[tag] && cache_command),.start_kind(cache_kind),
                .start_line_shift(cache_line_shift),.start_local_base(command_destination),
                .start_backing(command_source),.start_victim_backing(cache_victim_backing),
                .start_victim_entry(cache_victim_entry),.start_victim_dirty(cache_victim_dirty),
                .start_flush_dirty(cache_dirty_entries),.start_ready(cache_ready),.start_accept(unused_start_accept),
                .allocated(cache_allocated),.pending(cache_pending),.terminal(unused_terminal),.failed(unused_failed),
                .writeback_ready(cache_read_ready && oldest==1'(tag) && available==6'd32),
                .progress(progress_match && selected_cache),.reply(reply_match && selected_cache),.reply_error(reply_error),
                .progress_confirmed(progress_confirmed),.reply_confirmed(reply_confirmed),
                .progress_accept(cache_progress),.reply_accept(cache_reply),
                .writeback_entry_valid(cache_wb_valid[tag]),.writeback_offer_valid(cache_wb_offer[tag]),
                .writeback_entry(cache_wb_entry[tag]),.writeback_line_offset(cache_wb_offset[tag]),
                .writeback_local_address(cache_wb_local[tag]),.writeback_victim_address(cache_wb_remote[tag]),
                .writeback_next_valid(cache_wb_next_valid[tag]),.writeback_next_entry(cache_wb_next_entry[tag]),
                .writeback_next_offset(cache_wb_next_offset[tag]),.writeback_next_address(cache_wb_next_address[tag]),
                .writeback_offer_bytes(cache_wb_bytes[tag]),.writeback_commit_bytes(cache_committed),
                .writeback_confirmed(cache_confirmed),.writeback_confirmed_after(cache_confirmed_after),
                .clear_dirty(cache_cleared[tag]),
                .ingress(ingress_match && selected_cache && oldest==1'(tag)),.ingress_offset(ingress_offset),
                .ingress_data(ingress_data),.fill_fetch_ready(cache_fetch[tag]),.ingress_accept(cache_ingress),
                .wait_live(cache_live),.wait_commit(cache_success),.discard(1'b0),.service_budget(publication_budget),
                .prior_service_bytes(cache_demand),.used_service_bytes(unused_used_service),
                .wait_ready(cache_wait_ready),.wait_error(cache_wait_failure),
                .consume_accept(cache_consumed),.discard_accept(unused_discard),
                .fill_slice_valid(cache_slice),.fill_slice_address(cache_slice_address),.fill_slice_data(cache_slice_data),
                .publish_fill(cache_installed[tag]),.fill_entry(cache_fill_entry[tag]),
                .fill_local_base(cache_fill_local[tag]),.fill_source(cache_fill_source[tag]),.fill_extent(cache_fill_size[tag])
            );
        end else begin:ordinary_tag
            assign cache_slots[tag]=0;
            assign cache_wb_valid[tag]=0;assign cache_wb_offer[tag]=0;assign cache_fetch[tag]=0;
            assign cache_cleared[tag]=0;assign cache_installed[tag]=0;
            assign cache_wb_entry[tag]=0;assign cache_fill_entry[tag]=0;assign cache_wb_offset[tag]=0;
            assign cache_wb_local[tag]=0;assign cache_wb_remote[tag]=0;
            assign cache_wb_next_valid[tag]=0;assign cache_wb_next_entry[tag]=0;
            assign cache_wb_next_offset[tag]=0;assign cache_wb_next_address[tag]=0;
            assign cache_fill_local[tag]=0;assign cache_fill_source[tag]=0;assign cache_fill_size[tag]=0;
            assign cache_wb_bytes[tag]=0;
            assign slot_generation[tag]=normal_generation;
            assign slot_active_generation[tag]=normal_active_generation;
            assign slot_ready[tag]=normal_ready;
            assign slot_bad[tag]=normal_bad;assign slot_bad_address[tag]=normal_bad_address;
            assign allocated[tag]=normal_allocated;assign pending[tag]=normal_pending;
            assign slot_ingress[tag]=normal_ingress;assign slot_reply[tag]=normal_reply;
            assign slot_progress[tag]=normal_progress;assign slot_commit[tag]=normal_committed;
            assign payload_base[tag]=normal_base;assign payload_size[tag]=normal_size;
            assign lease_valid[tag]=normal_lease;assign lease_writes[tag]=normal_write;
            assign cursor[tag]=normal_cursor;assign next_cursor[tag]=normal_next_cursor;
            assign slot_waiting[tag]=normal_waiting;assign slot_error[tag]=normal_error;
            assign slot_deadline[tag]=normal_deadline;assign published[tag]=normal_publish;
            assign slot_service[tag]=normal_service;assign slot_address[tag]=normal_address;
            assign slot_bytes[tag]=normal_bytes;assign slot_data[tag]=normal_data;assign prior_service[tag]=normal_demand;
            wire unused_cache_controls=&{1'b0,cache_victim_dirty,cache_line_shift,cache_victim_entry,
                cache_victim_backing,cache_read_ready,cache_read_backing,CACHE_ENTRIES};
        end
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
