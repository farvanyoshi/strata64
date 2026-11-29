// One inbound DMA allocation with a shadow payload. Each service edge hands
// at most 32 bytes to the destination publication path. The receiver keeps
// those bytes private until publish. Instruction staging and local payloads
// hold separate leases. A failed wait retains its lease.
module strata_dma_inbound #(
    parameter integer LOCAL_BYTES=524288,
    parameter bit CHECK_SOURCE=1,
    parameter bit ALLOW_OUTBOUND=0,
    parameter integer STAGE_BYTES=0
) (
    input wire clk,reset,
    input wire command,
    input wire [63:0] command_source,command_destination,command_bytes,
    output wire command_ready,command_bad_address,
    output wire [63:0] bad_address,
    output wire [127:0] command_generation,
    output wire [127:0] active_generation,
    input wire ingress,reply,reply_error,
    input wire [127:0] ingress_generation,reply_generation,
    input wire [63:0] ingress_offset,
    input wire [255:0] ingress_data,
    output wire ingress_accept,reply_accept,
    output wire allocated,pending,lease_valid,stage_lease_valid,
    output reg [63:0] lease_base,lease_bytes,
    input wire wait_start,
    input wire wait_timed,wait_advance,
    input wire [63:0] wait_budget,
    output reg waiting,
    output wire wait_error,wait_deadline,publish,
    output wire service_valid,
    output wire [63:0] service_address,
    output wire [5:0] service_bytes,
    output wire [255:0] service_data,
    input wire command_stage,
    output reg staging,
    output reg [63:0] stage_source,
    input wire command_put,command_copy,progress,beat_available,
    input wire [63:0] progress_confirmed,reply_confirmed,
    input wire [5:0] publication_budget,
    input wire [5:0] outbound_limit,
    input wire outbound_bad_target,
    output wire progress_accept,lease_write,
    output reg external_only,
    output wire [63:0] external_base,external_offset,next_external_offset,
    output wire [5:0] external_commit_bytes,prior_service_bytes
);
    localparam integer PAYLOAD_BYTES=LOCAL_BYTES>STAGE_BYTES ? LOCAL_BYTES : STAGE_BYTES;
    localparam integer ROWS=(PAYLOAD_BYTES-1)/32+1;
    localparam integer ROW_WIDTH=$clog2(ROWS);
    generate if(LOCAL_BYTES<64 || LOCAL_BYTES%32!=0)begin:invalid_geometry
        initial $fatal(1,"inbound DMA needs at least two complete 32-byte staging rows");
    end endgenerate
    localparam [1:0] FREE=0,PENDING=1,READY=2,ERROR=3;
    localparam [64:0] DRAM_BYTES=65'd1073741824, SHARED_BYTES=65'd33554432;
    reg [1:0] state;
    reg [127:0] generation;
    reg [63:0] received,served;
    reg timed,wait_failed;
    reg [63:0] deadline_remaining;
    reg [255:0] payload[0:ROWS-1];
    reg [255:0] next_payload;

    wire outgoing=ALLOW_OUTBOUND && command_put && !command_stage;
    wire global_only=ALLOW_OUTBOUND && command_copy && !command_stage;
    wire [63:0] payload_base=outgoing ? command_source : command_destination;
    wire [64:0] payload_end={1'b0,payload_base}+{1'b0,command_bytes};
    wire [63:0] global_base=outgoing ? command_destination : command_source;
    wire [64:0] global_end={5'b0,global_base[59:0]}+{1'b0,command_bytes};
    wire payload_in_range=payload_end<=(command_stage ? 65'(STAGE_BYTES) : 65'(LOCAL_BYTES));
    wire global_in_range=!CHECK_SOURCE || (global_base[63:60]==0 && global_end<=DRAM_BYTES) ||
        (global_base[63:60]==1 && global_end<=SHARED_BYTES);
    assign command_bad_address=command_bytes!=0 && !global_only && (!payload_in_range || !global_in_range);
    assign bad_address=(!outgoing || payload_in_range) && !global_in_range ? global_base : payload_base;
    assign command_ready=(state==FREE || publish) && !(&generation);
    assign command_generation=generation+128'd1;
    assign active_generation=generation;
    assign allocated=state!=FREE;
    assign pending=state==PENDING;
    wire lease_held=allocated && !publish && lease_bytes!=0 && !external_only;
    assign lease_valid=lease_held && !staging;
    assign stage_lease_valid=lease_held && staging;

    wire [63:0] input_left=lease_bytes-received;
    wire [63:0] input_bytes=input_left>64'd32 ? 64'd32 : input_left;
    assign ingress_accept=ingress && lease_write && state==PENDING && ingress_generation==generation &&
        ingress_offset==received && input_left!=0;
    wire input_complete=received==lease_bytes ||
        (ingress_accept && input_left<=64'd32);
    wire reply_match=reply && state==PENDING && reply_generation==generation;
    wire outbound_reply_accept,outbound_reply_error;
    assign reply_accept=lease_write ? reply_match && (reply_error || input_complete) :
        outbound_reply_accept;
    wire terminal_error=lease_write ? reply_error : outbound_reply_error;

    wire success=state==READY || (reply_accept && !terminal_error);
    wire [63:0] output_left=lease_bytes-served;
    wire wait_due=waiting && !wait_failed && (!timed || deadline_remaining==0);
    assign wait_error=wait_due && (state==ERROR || (reply_accept && terminal_error));
    assign service_valid=waiting && !wait_failed && success && lease_write && output_left!=0;
    assign service_address=lease_base+served;
    assign service_bytes=service_valid ? (output_left>32 ? 6'd32 : output_left[5:0]) : 6'b0;
    wire [63:0] next_served=served+64'(service_bytes);
    // A final ingress packet and response can tie with the initial service.
    assign service_data=service_valid && ingress_accept && ingress_offset==served ?
        ingress_data : next_payload;
    wire publication_complete;
    assign publish=wait_due && success && publication_complete;
    assign wait_deadline=wait_due && timed && !publish && !wait_error;

    generate if(ALLOW_OUTBOUND)begin:outbound
        reg put;
        reg [63:0] destination,cursor,publication_left;
        wire [63:0] budget={58'b0,publication_budget};
        assign lease_write=!put;
        assign external_base=destination;
        assign external_offset=cursor;
        assign next_external_offset=cursor+64'(external_commit_bytes);
        // The SRAM writes may run ahead of the logical service reservation.
        // The undo view hides them until the successful wait boundary.
        assign publication_complete=put || publication_left<=budget;
        assign prior_service_bytes=waiting && !wait_failed && state==READY && lease_write ?
            (publication_left>64'd32 ? 6'd32 : publication_left[5:0]) : 6'b0;
        // A success response may name the final chunk of an invalid scatter.
        // There is no write to confirm. Only that terminal event can expose
        // the block error; a progress event on the invalid target is rejected.
        wire invalid_last=outbound_bad_target && outbound_limit!=0 &&
            lease_bytes-cursor<=64'(outbound_limit);
        assign outbound_reply_error=reply_error || invalid_last;
        wire [5:0] unused_beat_bytes;
        strata_dma_write_progress advance(
            .beat_available(beat_available),.extent(lease_bytes),.offset(cursor),
            .chunk_limit(outbound_limit),
            .progress(progress && put && pending),.reply(reply_match && put),
            .reply_error(outbound_reply_error),.confirmed(progress_confirmed),
            .reply_confirmed(!reply_error && invalid_last ? cursor : reply_confirmed),
            .progress_accept(progress_accept),.reply_accept(outbound_reply_accept),
            .beat_bytes(unused_beat_bytes),.committed_bytes(external_commit_bytes)
        );
        always @(posedge clk)begin
            if(reset)begin
                put<=0;destination<=0;cursor<=0;publication_left<=0;
            end else begin
                if(wait_start && allocated && !waiting)publication_left<=lease_bytes;
                else if(waiting && !wait_failed && success && lease_write)
                    publication_left<=publication_left>budget ? publication_left-budget : 64'b0;
                if(external_commit_bytes!=0)cursor<=next_external_offset;
                if(command && command_ready && !command_bad_address)begin
                    put<=outgoing;destination<=command_destination;cursor<=0;
                end
            end
        end
    end else begin:no_outbound
        assign lease_write=1;
        assign publication_complete=output_left<=64'd32;
        assign outbound_reply_accept=0;
        assign outbound_reply_error=0;
        assign progress_accept=0;
        assign external_base=0;
        assign external_offset=0;
        assign next_external_offset=0;
        assign external_commit_bytes=0;
        assign prior_service_bytes=0;
        wire unused_outbound = &{1'b0,progress,beat_available,progress_confirmed,
            reply_confirmed,publication_budget,outbound_limit,outbound_bad_target};
    end endgenerate

    always @(posedge clk)begin
        if(reset)begin
            state<=FREE;generation<=0;lease_base<=0;lease_bytes<=0;
            external_only<=0;staging<=0;stage_source<=0;
            waiting<=0;received<=0;served<=0;next_payload<=0;
            timed<=0;wait_failed<=0;deadline_remaining<=0;
        end else begin
            if(ingress_accept)begin
                payload[ROW_WIDTH'(received>>5)]<=ingress_data;
                received<=received+input_bytes;
                if(received==0)next_payload<=ingress_data;
            end
            if(reply_accept)state<=terminal_error ? ERROR : READY;
            if(wait_start && allocated && !waiting)begin
                waiting<=1;served<=0;
                timed<=wait_timed;deadline_remaining<=wait_timed ? wait_budget-64'd1 : 64'b0;
                wait_failed<=0;
            end else if(waiting && timed && wait_advance && deadline_remaining!=0)
                deadline_remaining<=deadline_remaining-64'd1;
            if(service_valid && !publish)begin
                served<=next_served;
                if(output_left>32)
                    next_payload<=ingress_accept && ingress_offset==next_served ?
                        ingress_data : payload[ROW_WIDTH'(next_served>>5)];
            end
            if(wait_error || wait_deadline)wait_failed<=1;
            if(publish)begin
                state<=FREE;waiting<=0;
            end
            if(command && command_ready && !command_bad_address)begin
                state<=command_bytes==0 ? READY : PENDING;
                generation<=command_generation;
                lease_base<=payload_base;lease_bytes<=command_bytes;
                external_only<=global_only;
                staging<=command_stage;
                stage_source<=command_stage ? command_source : 64'b0;
                received<=0;served<=0;
            end
        end
    end
endmodule
