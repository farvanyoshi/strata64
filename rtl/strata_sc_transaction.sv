// One cache transaction behind a common DMA tag. The caller checks leases,
// geometry, fabric identity, request order and the wait's F/T deadline.
module strata_sc_transaction #(
    parameter integer ENTRIES=2048,
    localparam integer ENTRY_BITS=ENTRIES>1 ? $clog2(ENTRIES) : 1
) (
    input wire clk,reset,
    input wire start,
    input wire [1:0] start_kind, // 0 resident fill, 1 fill miss, 2 flush
    input wire [3:0] start_line_shift,
    input wire [63:0] start_local_base,start_backing,start_victim_backing,
    input wire [ENTRY_BITS-1:0] start_victim_entry,
    input wire start_victim_dirty,
    input wire [ENTRIES-1:0] start_flush_dirty,
    output wire start_ready,start_accept,allocated,pending,terminal,failed,

    input wire writeback_ready,progress,reply,reply_error,
    input wire [63:0] progress_confirmed,reply_confirmed,
    output wire progress_accept,reply_accept,
    output wire writeback_entry_valid,writeback_offer_valid,
    output wire [ENTRY_BITS-1:0] writeback_entry,
    output wire [9:0] writeback_line_offset,
    output wire [63:0] writeback_local_address,writeback_victim_address,
    output wire writeback_next_valid,
    output wire [ENTRY_BITS-1:0] writeback_next_entry,
    output wire [9:0] writeback_next_offset,
    output wire [63:0] writeback_next_address,
    output wire [5:0] writeback_offer_bytes,writeback_commit_bytes,
    output wire [63:0] writeback_confirmed,writeback_confirmed_after,
    output wire clear_dirty,

    input wire ingress,
    input wire [63:0] ingress_offset,
    input wire [255:0] ingress_data,
    output wire fill_fetch_ready,ingress_accept,
    input wire wait_live,wait_commit,discard,
    input wire [5:0] service_budget,
    output wire [5:0] prior_service_bytes,used_service_bytes,
    output wire wait_ready,wait_error,consume_accept,discard_accept,
    output wire fill_slice_valid,
    output wire [63:0] fill_slice_address,
    output wire [255:0] fill_slice_data,
    output wire publish_fill,
    output wire [ENTRY_BITS-1:0] fill_entry,
    output wire [63:0] fill_local_base,fill_source,
    output wire [10:0] fill_extent
);
    localparam [1:0] FILL_HIT=2'd0,FILL_MISS=2'd1,FLUSH=2'd2;
    localparam [1:0] FREE=2'd0,PENDING=2'd1,READY=2'd2,ERROR=2'd3;
    reg [1:0] state;
    reg fill;
    reg [63:0] local_base,backing,victim_backing;
    reg [ENTRY_BITS-1:0] victim_entry;
    reg [3:0] line_shift;
    wire [10:0] line_bytes=11'd1<<line_shift;
    reg [10:0] received,served,publication_left;
    reg [255:0] payload[0:31];
    reg [255:0] payload_read,payload_forward;
    reg forward_valid;

    wire new_fill=start_kind==FILL_MISS;
    wire victim_in_range;
    if(ENTRIES<(1<<ENTRY_BITS))begin:check_victim_range
        assign victim_in_range=start_victim_entry<ENTRY_BITS'(ENTRIES);
    end else begin:all_victims_in_range
        assign victim_in_range=1;
    end
    wire [ENTRIES-1:0] start_dirty=start_kind==FLUSH ? start_flush_dirty :
        new_fill && start_victim_dirty ? {{(ENTRIES-1){1'b0}},1'b1}<<start_victim_entry : {ENTRIES{1'b0}};

    assign allocated=!reset && state!=FREE;
    assign pending=!reset && state==PENDING;
    assign terminal=!reset && (state==READY || state==ERROR);
    assign failed=!reset && state==ERROR;

    wire wb_start_ready,wb_active,wb_terminal,wb_failed,wb_reply_accept;
    wire retire=consume_accept || discard_accept;
    wire slot_start_ready=!reset && (state==FREE || retire) && start_kind<=FLUSH &&
        (!new_fill || victim_in_range);
    assign start_ready=slot_start_ready && wb_start_ready;

    // A final dirty-victim progress beat can precede first ingress on the
    // same boundary. The fabric supplies the new line after that write.
    wire finishes_victim=progress_accept && {1'b0,writeback_line_offset}+11'd32==line_bytes;
    assign fill_fetch_ready=pending && fill && received<line_bytes &&
        (!writeback_entry_valid || finishes_victim);
    assign ingress_accept=fill_fetch_ready && ingress && ingress_offset==64'(received);
    wire [10:0] ingress_end=received+11'd32;
    wire complete_payload=received==line_bytes || (ingress_accept && ingress_end==line_bytes);
    wire eligible_reply=pending && reply && (reply_error || !fill || complete_payload);
    // With no dirty work the cursor completes locally. A clean fill still
    // needs a terminal fabric response, with a zero prefix on error.
    assign reply_accept=wb_active ? wb_reply_accept :
        eligible_reply && wb_terminal && !wb_failed && (!reply_error || reply_confirmed==0);

    strata_sc_writeback #(.ENTRIES(ENTRIES)) writeback(
        .clk(clk),.reset(reset),.start(start && slot_start_ready),.retire(retire),
        .dirty_entries(start_dirty),.line_shift(start_line_shift),.beat_ready(writeback_ready),
        .progress(progress && pending),.reply(eligible_reply),.reply_error(reply_error),
        .progress_confirmed(progress_confirmed),.reply_confirmed(reply_confirmed),
        .start_ready(wb_start_ready),.start_accept(start_accept),
        .active(wb_active),.terminal(wb_terminal),.failed(wb_failed),
        .entry_valid(writeback_entry_valid),.entry(writeback_entry),.line_offset(writeback_line_offset),
        .next_entry_valid(writeback_next_valid),.next_entry(writeback_next_entry),
        .next_line_offset(writeback_next_offset),
        .offer_valid(writeback_offer_valid),.offer_bytes(writeback_offer_bytes),
        .committed_bytes(writeback_commit_bytes),.confirmed(writeback_confirmed),
        .confirmed_after(writeback_confirmed_after),.progress_accept(progress_accept),
        .reply_accept(wb_reply_accept),.clear_dirty(clear_dirty)
    );

    wire [63:0] writeback_line_base=fill ? local_base : local_base+(64'(writeback_entry)<<line_shift);
    assign writeback_local_address=writeback_entry_valid ? writeback_line_base+64'(writeback_line_offset) : 0;
    wire [63:0] writeback_next_base=fill ? local_base : local_base+(64'(writeback_next_entry)<<line_shift);
    assign writeback_next_address=writeback_next_valid ? writeback_next_base+64'(writeback_next_offset) : 0;
    // Flush gets each backing address from the leased directory entry.
    assign writeback_victim_address=writeback_entry_valid && fill ? victim_backing+64'(writeback_line_offset) : 0;

    wire result_ready=(!reset && state==READY) || (reply_accept && !reply_error);
    assign wait_error=failed || (reply_accept && reply_error);
    assign discard_accept=discard && (result_ready || wait_error);
    wire serving=wait_live && fill && result_ready && !discard_accept;
    wire [5:0] budget=service_budget>6'd32 ? 6'd32 : service_budget;
    assign prior_service_bytes=!reset && wait_live && fill && state==READY && !discard ?
        (publication_left>11'd32 ? 6'd32 : publication_left[5:0]) : 0;
    assign used_service_bytes=serving ?
        (publication_left>11'(budget) ? budget : publication_left[5:0]) : 0;

    // Physical slices go to the caller's private fill view. Logical service
    // can lag behind these slices when an external write consumes capacity.
    assign fill_slice_valid=serving && served<line_bytes;
    // The undo view needs the private prefix even after all slices arrive.
    assign fill_slice_address=fill ? local_base+64'(served) : 0;
    assign fill_slice_data=fill_slice_valid ? (forward_valid ? payload_forward : payload_read) : 0;
    wire [10:0] served_after=served+(fill_slice_valid ? 11'd32 : 11'd0);
    wire prefetch_payload=fill_slice_valid && served_after<line_bytes;
    // A two-beat line can deliver its last ingress with the first slice.
    wire forward_payload=ingress_accept && (received==0 || (prefetch_payload && served_after==received));
    assign wait_ready=result_ready && (!fill ||
        (publication_left<=11'(used_service_bytes) && served_after==line_bytes));
    assign consume_accept=wait_commit && wait_live && wait_ready && !discard_accept;
    assign publish_fill=consume_accept && fill;
    assign fill_entry=fill ? victim_entry : {ENTRY_BITS{1'b0}};
    assign fill_local_base=fill ? local_base : 0;
    assign fill_source=fill ? backing : 0;
    assign fill_extent=fill ? line_bytes : 0;

    always @(posedge clk)begin
        if(ingress_accept)payload[received[9:5]]<=ingress_data;
        if(prefetch_payload)payload_read<=payload[served_after[9:5]];
        if(reset || retire || start_accept)forward_valid<=0;
        else if(forward_payload)begin
            payload_forward<=ingress_data;
            forward_valid<=1;
        end else if(prefetch_payload)forward_valid<=0;
    end

    always @(posedge clk)begin
        if(reset || (retire && !start_accept))begin
            state<=FREE;fill<=0;local_base<=0;backing<=0;victim_backing<=0;
            victim_entry<=0;line_shift<=4'd6;received<=0;served<=0;publication_left<=0;
        end else if(start_accept)begin
            state<=(start_kind==FILL_HIT || (start_kind==FLUSH && !(|start_dirty))) ? READY : PENDING;
            fill<=new_fill;local_base<=start_local_base;backing<=start_backing;
            victim_backing<=start_victim_backing;victim_entry<=start_victim_entry;line_shift<=start_line_shift;
            received<=0;served<=0;publication_left<=new_fill ? (11'd1<<start_line_shift) : 0;
        end else begin
            if(ingress_accept)received<=ingress_end;
            if(reply_accept)state<=reply_error ? ERROR : READY;
            if(used_service_bytes!=0)publication_left<=publication_left-11'(used_service_bytes);
            if(fill_slice_valid)served<=served_after;
        end
    end
endmodule
