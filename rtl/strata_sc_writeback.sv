// Walk one captured bitmap in cache entry order. The caller checks request
// identity, leases and whether the selected SRAM beat can use shared service.
module strata_sc_writeback #(
    parameter integer ENTRIES=2048,
    localparam integer ENTRY_BITS=ENTRIES>1 ? $clog2(ENTRIES) : 1
) (
    input wire clk,reset,
    input wire start,retire,
    input wire [ENTRIES-1:0] dirty_entries,
    input wire [3:0] line_shift,
    input wire beat_ready,progress,reply,reply_error,
    // Successful responses have no cumulative field. Errors report the
    // already confirmed prefix, including any progress accepted on this edge.
    input wire [63:0] progress_confirmed,reply_confirmed,
    output wire start_ready,start_accept,
    output wire active,terminal,failed,
    output wire entry_valid,
    output wire [ENTRY_BITS-1:0] entry,
    output reg [9:0] line_offset,
    output wire offer_valid,
    output wire [5:0] offer_bytes,committed_bytes,
    output wire [63:0] confirmed,confirmed_after,
    output wire progress_accept,reply_accept,
    output wire clear_dirty
);
    localparam [1:0] FREE=2'd0,ACTIVE=2'd1,COMPLETE=2'd2,FAILED=2'd3;
    localparam integer PREFIX_BITS=$clog2(1024*ENTRIES+1);
    localparam integer LEAVES=1<<ENTRY_BITS;
    localparam integer NODES=2*LEAVES-1;
    initial if(ENTRIES<1 || ENTRIES>2048)$fatal(1,"cache writeback requires 1 to 2048 entries");

    reg [1:0] state;
    reg [3:0] captured_shift;
    reg [ENTRIES-1:0] remaining;
    reg [PREFIX_BITS-1:0] written;
    wire any_dirty[0:NODES-1],multiple_dirty[0:NODES-1];
    wire [ENTRY_BITS-1:0] first_dirty[0:NODES-1];

    // A balanced tree keeps selection and the last-entry test logarithmic.
    for(genvar bit_index=0;bit_index<LEAVES;bit_index=bit_index+1)begin:leaf
        localparam integer NODE=LEAVES-1+bit_index;
        if(bit_index<ENTRIES)begin:present
            assign any_dirty[NODE]=remaining[bit_index];
        end else begin:padding
            assign any_dirty[NODE]=1'b0;
        end
        assign multiple_dirty[NODE]=1'b0;
        assign first_dirty[NODE]=ENTRY_BITS'(bit_index);
    end
    for(genvar node=0;node<LEAVES-1;node=node+1)begin:branch
        localparam integer LEFT=2*node+1,RIGHT=2*node+2;
        assign any_dirty[node]=any_dirty[LEFT] || any_dirty[RIGHT];
        assign multiple_dirty[node]=multiple_dirty[LEFT] || multiple_dirty[RIGHT] ||
            (any_dirty[LEFT] && any_dirty[RIGHT]);
        assign first_dirty[node]=any_dirty[LEFT] ? first_dirty[LEFT] : first_dirty[RIGHT];
    end

    assign active=!reset && state==ACTIVE;
    assign terminal=!reset && (state==COMPLETE || state==FAILED);
    assign failed=!reset && state==FAILED;
    assign entry_valid=active && any_dirty[0];
    assign entry=any_dirty[0] ? first_dirty[0] : {ENTRY_BITS{1'b0}};
    assign offer_valid=entry_valid && beat_ready;
    assign confirmed=64'(written);
    // This boundary's old request prefix is available even during slot reuse.
    assign confirmed_after=confirmed+64'(committed_bytes);

    wire [10:0] line_bytes=11'd1<<captured_shift;
    wire [10:0] line_left=entry_valid ? line_bytes-{1'b0,line_offset} : 11'b0;
    wire [5:0] next_beat_bytes;
    assign offer_bytes=offer_valid ? next_beat_bytes : 6'b0;
    // The directory clears entry on the same edge that commits its final beat.
    assign clear_dirty=committed_bytes!=0 && 11'(committed_bytes)==line_left;

    // The chunk helper checks the absolute prefix through this line. Success
    // can fold in one final beat only when no later dirty entry remains.
    strata_dma_write_progress chunks(
        .beat_available(offer_valid),.extent(confirmed+64'(line_left)),.offset(confirmed),
        .chunk_limit(6'd32),.progress(active && progress),
        .reply(active && reply && (reply_error || !multiple_dirty[0])),.reply_error(reply_error),
        .confirmed(progress_confirmed),.reply_confirmed(reply_confirmed),
        .progress_accept(progress_accept),.reply_accept(reply_accept),
        .beat_bytes(next_beat_bytes),.committed_bytes(committed_bytes)
    );

    // A consuming wait can retire an accepted same-boundary reply.
    wire retiring=retire && (terminal || reply_accept);
    assign start_ready=!reset && (state==FREE || retiring) && line_shift>=4'd6 && line_shift<=4'd10;
    assign start_accept=start && start_ready;
    always @(posedge clk)begin
        if(reset || (retiring && !start_accept))begin
            state<=FREE;
            captured_shift<=4'd6;
            remaining<=0;
            written<=0;
            line_offset<=0;
        end else if(start_accept)begin
            state<=(|dirty_entries) ? ACTIVE : COMPLETE;
            captured_shift<=line_shift;
            remaining<=dirty_entries;
            written<=0;
            line_offset<=0;
        end else begin
            if(committed_bytes!=0)begin
                written<=PREFIX_BITS'(confirmed_after);
                line_offset<=clear_dirty ? 10'b0 : line_offset+10'(committed_bytes);
            end
            if(clear_dirty)remaining[entry]<=1'b0;
            if(reply_accept)state<=reply_error ? FAILED : COMPLETE;
        end
    end
endmodule
