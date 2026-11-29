module tb_sc_writeback #(
    parameter integer ENTRIES=2048,
    localparam integer ENTRY_BITS=ENTRIES>1 ? $clog2(ENTRIES) : 1
);
    reg clk=0,reset=1;
    reg start=0,retire=0;
    reg [ENTRIES-1:0] dirty_entries=0;
    reg [3:0] line_shift=4'd6;
    reg beat_ready=1,progress=0,reply=0,reply_error=0;
    reg [63:0] progress_confirmed=0,reply_confirmed=0;
    wire start_ready,start_accept,active,terminal,failed,entry_valid,offer_valid;
    wire [ENTRY_BITS-1:0] entry;
    wire [9:0] line_offset;
    wire next_entry_valid;
    wire [ENTRY_BITS-1:0] next_entry;
    wire [9:0] next_line_offset;
    wire [5:0] offer_bytes,committed_bytes;
    wire [63:0] confirmed,confirmed_after;
    wire progress_accept,reply_accept,clear_dirty;
    strata_sc_writeback #(.ENTRIES(ENTRIES)) dut(.*);

    bit running=0,done=0,error=0;
    integer ordered_entries[0:ENTRIES-1];
    integer count=0,line_bytes=64,checks=0;
    longint unsigned prefix=0;

    task automatic step;
        longint unsigned extent,after_progress,after_events;
        bit at_entry,offer,accept_progress,accept_reply,commit,clear;
        bit retires,ready_for_start,accept_start,next_valid;
        integer head,next_head,next_offset;
        begin
            // The oracle retains the sorted entry list. Division of the
            // cumulative prefix identifies the outstanding line and offset.
            extent=64'(count)*64'(line_bytes);
            head=prefix<extent ? ordered_entries[int'(prefix/64'(line_bytes))] : 0;
            at_entry=!reset && running && prefix<extent;
            offer=at_entry && beat_ready;
            accept_progress=progress && offer && progress_confirmed==prefix+64'd32;
            after_progress=prefix+(accept_progress ? 64'd32 : 64'd0);
            accept_reply=!reset && running && reply &&
                (reply_error ? reply_confirmed==after_progress :
                 (prefix==extent || (offer && prefix+64'd32==extent)));
            commit=accept_progress || (accept_reply && !reply_error && offer);
            after_events=prefix+(commit ? 64'd32 : 64'd0);
            clear=commit && after_events%64'(line_bytes)==0;
            next_valid=at_entry && !accept_reply && after_events<extent;
            next_head=next_valid ? ordered_entries[int'(after_events/64'(line_bytes))] : 0;
            next_offset=next_valid ? int'(after_events%64'(line_bytes)) : 0;
            retires=!reset && retire && (done || accept_reply);
            ready_for_start=!reset && ((!running && !done) || retires) &&
                line_shift>=4'd6 && line_shift<=4'd10;
            accept_start=start && ready_for_start;

            #1;
            if(active!==(!reset && running) || terminal!==(!reset && done) ||
               failed!==(!reset && error) || start_ready!==ready_for_start || start_accept!==accept_start)
                $fatal(1,"boundary %0d state mismatch active=%b terminal=%b failed=%b start=%b/%b",
                    checks,active,terminal,failed,start_accept,ready_for_start);
            if(entry_valid!==at_entry || entry!==ENTRY_BITS'(head) ||
               line_offset!==10'(prefix%64'(line_bytes)) ||
               offer_valid!==offer || offer_bytes!==(offer ? 6'd32 : 6'b0))
                $fatal(1,"boundary %0d wrong offer head=%0d offset=%0d available=%b",
                    checks,entry,line_offset,offer_valid);
            if(progress_accept!==accept_progress || reply_accept!==accept_reply ||
               committed_bytes!==(commit ? 6'd32 : 6'b0) || clear_dirty!==clear ||
               confirmed!==prefix || confirmed_after!==after_events)
                $fatal(1,"boundary %0d wrong confirmation at %0d for offer %0d:%0d, progress=%b reply=%b clear=%b after=%0d",
                    checks,prefix,head,line_offset,progress_accept,reply_accept,clear_dirty,confirmed_after);
            if(next_entry_valid!==next_valid || next_entry!==ENTRY_BITS'(next_head) ||
               next_line_offset!==10'(next_offset))
                $fatal(1,"boundary %0d wrong next entry %b:%0d:%0d, expected %b:%0d:%0d",
                    checks,next_entry_valid,next_entry,next_line_offset,next_valid,next_head,next_offset);

            #1;clk=1;#1;clk=0;
            if(reset || retires || accept_start)begin
                running=0;
                done=0;
                error=0;
                prefix=0;
                count=0;
                line_bytes=64;
                if(accept_start)begin
                    line_bytes=1<<line_shift;
                    for(integer i=0;i<ENTRIES;i=i+1)
                        if(dirty_entries[i])begin
                            ordered_entries[count]=i;
                            count=count+1;
                        end
                    running=count>0;
                    done=count==0;
                end
            end else begin
                prefix=after_events;
                if(accept_reply)begin
                    running=0;
                    done=1;
                    error=reply_error;
                end
            end
            checks=checks+1;
            start=0;
            retire=0;
            beat_ready=1;
            progress=0;
            reply=0;
            reply_error=0;
        end
    endtask

    task automatic launch(input [ENTRIES-1:0] selected,input [3:0] shift);
        dirty_entries=selected;
        line_shift=shift;
        start=1;
        step();
    endtask

    task automatic advance_beat(input [63:0] cumulative);
        progress=1;
        progress_confirmed=cumulative;
        step();
    endtask

    task automatic complete(input bit failure,input [63:0] cumulative);
        reply=1;
        reply_error=failure;
        reply_confirmed=cumulative;
        step();
    endtask

    reg [ENTRIES-1:0] sparse,last_entry;
    initial begin
        #1;clk=1;#1;clk=0;
        reset=0;
        sparse=0;
        sparse[0]=1;
        sparse[ENTRIES/2]=1;
        sparse[ENTRIES-1]=1;
        last_entry=0;
        last_entry[ENTRIES-1]=1;

        launch(sparse,4'd5);
        launch(sparse,4'd11);
        launch({ENTRIES{1'b0}},4'd6);
        advance_beat(64'd32);
        complete(1,64'd0);
        launch(sparse,4'd7);
        retire=1;
        launch(last_entry,4'd6);

        // A false progress, nonexistent committed prefix and early
        // success all leave the first beat available.
        dirty_entries=0;
        line_shift=4'd10;
        advance_beat(64'd31);
        advance_beat(64'd64);
        beat_ready=0;
        advance_beat(64'd32);
        complete(1,64'd32);
        retire=1;
        complete(0,64'd0);
        advance_beat(64'd32);
        advance_beat(64'd32);
        beat_ready=0;
        complete(0,64'd0);
        // Success and a matching progress event describe the same final beat.
        reply=1;
        advance_beat(64'd64);
        advance_beat(64'd96);
        complete(1,64'd64);
        retire=1;
        step();

        // A stale progress event cannot turn an otherwise valid error into
        // a write or make the response claim a larger committed prefix.
        launch(last_entry,4'd6);
        reply=1;
        reply_error=1;
        reply_confirmed=64'd0;
        advance_beat(64'd64);
        retire=1;
        step();

        // Start a subsequent transaction while consuming a terminal reply.
        launch(last_entry,4'd6);
        advance_beat(64'd32);
        reply=1;
        retire=1;
        launch(last_entry,4'd10);
        for(integer beat=1;beat<32;beat=beat+1)advance_beat(64'(beat)*64'd32);
        complete(0,64'd0);
        retire=1;
        step();

        // Preserve a partial line when an error follows accepted progress.
        launch(sparse,4'd7);
        reply=1;
        reply_error=1;
        reply_confirmed=64'd0;
        advance_beat(64'd32);
        reply=1;
        reply_error=1;
        reply_confirmed=64'd64;
        advance_beat(64'd64);
        advance_beat(64'd96);
        complete(0,64'd0);
        retire=1;
        step();

        // An error can also accompany confirmation of an entire line. The
        // old line clears on that boundary even when a later line is pending.
        launch(sparse,4'd6);
        advance_beat(64'd32);
        reply=1;
        reply_error=1;
        reply_confirmed=64'd64;
        advance_beat(64'd64);
        retire=1;
        step();

        for(integer shift=6;shift<=10;shift=shift+1)begin
            launch(sparse,4'(shift));
            for(integer sent=32;sent<=count*line_bytes;sent=sent+32)
                advance_beat(64'(sent));
            beat_ready=0;
            complete(0,64'd0);
            retire=1;
            step();
        end

        // Cross every entry index with a full-capacity snapshot.
        launch({ENTRIES{1'b1}},4'd6);
        for(integer sent=32;sent<=64*ENTRIES;sent=sent+32)advance_beat(64'(sent));
        beat_ready=0;
        complete(1,64'(64*ENTRIES));
        reset=1;
        start=1;
        retire=1;
        advance_beat(64'd32);
        reset=0;
        step();
        $display("PASS: cache writeback (%0d entries, %0d boundaries)",ENTRIES,checks);
        $finish;
    end
endmodule
