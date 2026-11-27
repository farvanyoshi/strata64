// One externally confirmed DMA beat per core boundary. The caller checks
// request identity and supplies the scheduled SRAM beat and row boundary.
module strata_dma_write_progress (
    input wire beat_available,
    input wire [63:0] extent,offset,
    input wire [5:0] chunk_limit,
    input wire progress,reply,reply_error,
    input wire [63:0] confirmed,reply_confirmed,
    output wire progress_accept,reply_accept,
    output wire [5:0] beat_bytes,committed_bytes
);
    wire [63:0] remaining=extent-offset;
    assign beat_bytes=remaining>64'(chunk_limit) ? chunk_limit : remaining[5:0];
    wire [63:0] next_offset=offset+64'(beat_bytes);
    wire has_beat=beat_available && beat_bytes!=0;
    assign progress_accept=progress && has_beat && confirmed==next_offset;
    // Success may commit the final beat. An error can only confirm the
    // prefix already visible after the optional progress event.
    assign reply_accept=reply && (reply_error ?
        reply_confirmed==(progress_accept ? next_offset : offset) :
        (remaining==0 || (has_beat && remaining==64'(beat_bytes))));
    assign committed_bytes=progress_accept || (reply_accept && !reply_error && has_beat) ?
        beat_bytes : 6'b0;
endmodule
