module tb_sc_transaction #(
    parameter integer ENTRIES=5,
    localparam integer ENTRY_BITS=$clog2(ENTRIES)
);
    localparam [1:0] FILL_HIT=0,FILL_MISS=1,FLUSH=2;
    localparam [63:0] LOCAL_BASE=64'h10000,OLD_BACKING=64'h1000_0000_0000_0400;
    localparam [63:0] NEW_BACKING=64'h0000_0000_0000_0800;
    localparam [ENTRY_BITS-1:0] VICTIM=ENTRY_BITS'(ENTRIES/2);
    reg clk=0,reset=1,start=0;
    reg [1:0] start_kind=0;
    reg [3:0] start_line_shift=4'd6;
    reg [63:0] start_local_base=LOCAL_BASE,start_backing=NEW_BACKING,start_victim_backing=OLD_BACKING;
    reg [ENTRY_BITS-1:0] start_victim_entry=VICTIM;
    reg start_victim_dirty=0;
    reg [ENTRIES-1:0] start_flush_dirty=0;
    wire start_ready,start_accept,allocated,pending,terminal,failed;
    reg writeback_ready=1,progress=0,reply=0,reply_error=0;
    reg [63:0] progress_confirmed=0,reply_confirmed=0;
    wire progress_accept,reply_accept,writeback_entry_valid,writeback_offer_valid;
    wire [ENTRY_BITS-1:0] writeback_entry;
    wire [9:0] writeback_line_offset;
    wire [63:0] writeback_local_address,writeback_victim_address;
    wire writeback_next_valid;
    wire [ENTRY_BITS-1:0] writeback_next_entry;
    wire [9:0] writeback_next_offset;
    wire [63:0] writeback_next_address;
    wire [5:0] writeback_offer_bytes,writeback_commit_bytes;
    wire [63:0] writeback_confirmed,writeback_confirmed_after;
    wire clear_dirty;
    reg ingress=0;
    reg [63:0] ingress_offset=0;
    reg [255:0] ingress_data=0;
    wire fill_fetch_ready,ingress_accept;
    reg wait_live=0,wait_commit=0,discard=0;
    reg [5:0] service_budget=32;
    wire [5:0] prior_service_bytes,used_service_bytes;
    wire wait_ready,wait_error,consume_accept,discard_accept;
    wire fill_slice_valid,publish_fill;
    wire [63:0] fill_slice_address,fill_local_base,fill_source;
    wire [255:0] fill_slice_data;
    wire [ENTRY_BITS-1:0] fill_entry;
    wire [10:0] fill_extent;
    strata_sc_transaction #(.ENTRIES(ENTRIES)) dut(.*);

    function automatic [255:0] pattern(input integer version,part);
        for(integer byte_index=0;byte_index<32;byte_index=byte_index+1)
            pattern[byte_index*8 +:8]=8'(41*version+13*part+byte_index);
    endfunction

    // Independent destination view. A slice goes into private storage. A
    // publication installs the whole line, including a final same-edge slice.
    reg [255:0] resident[0:31],staging[0:31];
    reg [63:0] resident_backing,captured_source;
    reg [ENTRIES-1:0] dirty;
    integer published,cycle=0;
    always @(posedge clk)if(!reset)begin
        if(clear_dirty)dirty[writeback_entry]<=0;
        if(fill_slice_valid)staging[5'((fill_slice_address-LOCAL_BASE)>>5)]<=fill_slice_data;
        if(publish_fill)begin
            if(fill_entry!=VICTIM || fill_local_base!=LOCAL_BASE || fill_source!=captured_source)
                $fatal(1,"cycle %0d wrong captured fill identity",cycle);
            for(integer part=0;part<32;part=part+1)
                if(32*part<int'(fill_extent))
                    resident[part]<=fill_slice_valid && fill_slice_address==LOCAL_BASE+64'(32*part) ?
                        fill_slice_data : staging[part];
            resident_backing<=fill_source;
            published<=published+1;
        end
    end

    task automatic tick;
        #1;clk=1;#1;clk=0;
        start=0;progress=0;reply=0;reply_error=0;ingress=0;
        wait_live=0;wait_commit=0;discard=0;
        writeback_ready=1;service_budget=32;
        cycle=cycle+1;
    endtask

    task automatic expect_next(
        input bit valid,input [ENTRY_BITS-1:0] entry,input [9:0] offset,input [63:0] address
    );
        #1;
        if({writeback_next_valid,writeback_next_entry,writeback_next_offset,writeback_next_address}
           !=={valid,entry,offset,address})
            $fatal(1,"cycle %0d wrong next writeback %b:%0d:%0d:%h",
                cycle,writeback_next_valid,writeback_next_entry,writeback_next_offset,writeback_next_address);
    endtask

    task automatic launch(input [1:0] kind,input [3:0] shift,input bit victim_dirty);
        start=1;start_kind=kind;start_line_shift=shift;
        start_local_base=LOCAL_BASE;
        start_backing=kind==FILL_HIT ? resident_backing :
            resident_backing==OLD_BACKING ? NEW_BACKING : OLD_BACKING;
        start_victim_backing=resident_backing;
        start_victim_entry=VICTIM;start_victim_dirty=victim_dirty;
        captured_source=start_backing;
        #1;
        if(!start_ready || !start_accept)$fatal(1,"cycle %0d launch rejected",cycle);
        tick();
    endtask

    task automatic packet(input integer part,version);
        ingress=1;
        ingress_offset=64'(32*part);
        ingress_data=pattern(version,part);
    endtask

    task automatic expect_events(
        input bit moved,replied,received,cleared,input [63:0] before_bytes,after_bytes
    );
        #1;
        if({progress_accept,reply_accept,ingress_accept,clear_dirty}!=={moved,replied,received,cleared} ||
           writeback_confirmed!==before_bytes || writeback_confirmed_after!==after_bytes ||
           writeback_commit_bytes!==(after_bytes!=before_bytes ? 6'd32 : 6'd0))
            $fatal(1,"cycle %0d bad response or prefix at %0d (confirmed %0d -> %0d)",
                cycle,before_bytes,writeback_confirmed,writeback_confirmed_after);
    endtask

    task automatic expect_offer(
        input [ENTRY_BITS-1:0] chosen,input [9:0] offset,
        input [63:0] local_address,victim_address,input bit ready
    );
        #1;
        if(!writeback_entry_valid || writeback_entry!==chosen ||
           writeback_line_offset!==offset || writeback_local_address!==local_address ||
           writeback_victim_address!==victim_address || writeback_offer_valid!==ready ||
           writeback_offer_bytes!==(ready ? 6'd32 : 6'd0))
            $fatal(1,"cycle %0d wrong writeback offer, entry %0d offset %0d",cycle,writeback_entry,writeback_line_offset);
    endtask

    task automatic expect_service(
        input [5:0] old_demand,used,input integer part,version,input bit ready,publishes
    );
        #1;
        if(prior_service_bytes!==old_demand || used_service_bytes!==used ||
           fill_slice_valid!==(part>=0) || wait_ready!==ready || publish_fill!==publishes)
            $fatal(1,"cycle %0d wrong service (prior %0d used %0d ready %b publish %b)",
                cycle,prior_service_bytes,used_service_bytes,wait_ready,publish_fill);
        if(part>=0 && (fill_slice_address!==LOCAL_BASE+64'(32*part) ||
           fill_slice_data!==pattern(version,part)))
            $fatal(1,"cycle %0d bad private payload slice %0d",cycle,part);
    endtask

    task automatic expect_resident(input integer version,parts,input [63:0] expected_backing);
        if(resident_backing!==expected_backing)$fatal(1,"cycle %0d early or wrong residency",cycle);
        for(integer part=0;part<parts;part=part+1)
            if(resident[part]!==pattern(version,part))
                $fatal(1,"cycle %0d visible line changed at beat %0d",cycle,part);
    endtask

    task automatic drop_terminal;
        discard=1;
        #1;
        if(!terminal || !discard_accept || publish_fill)$fatal(1,"cycle %0d invalid discard",cycle);
        tick();
        #1;
        if(allocated)$fatal(1,"cycle %0d discarded tag stayed allocated",cycle);
    endtask

    initial begin
        resident_backing=OLD_BACKING;
        dirty=0;
        published=0;
        for(integer part=0;part<32;part=part+1)resident[part]=pattern(0,part);
        tick();
        reset=0;
        start=1;start_kind=2'd3;
        #1;if(start_ready || start_accept)$fatal(1,"reserved command kind admitted");
        tick();

        // A hit is a tagged no-op even if the selected resident is dirty.
        launch(FILL_HIT,4'd6,1);
        if(!allocated || !terminal || pending || failed || fill_fetch_ready)$fatal(1,"bad fill-hit status");
        progress=1;reply=1;packet(0,1);
        expect_events(0,0,0,0,0,0);
        tick();
        // Consume and reuse the shared tag on one boundary for an empty flush.
        start=1;start_kind=FLUSH;start_flush_dirty=0;wait_live=1;wait_commit=1;
        #1;
        if(!consume_accept || !start_accept || publish_fill)$fatal(1,"no-work reuse failed");
        tick();
        drop_terminal();

        launch(FILL_MISS,4'd6,0);
        start_backing=OLD_BACKING;start_local_base=0;start_line_shift=4'd10;
        if(!pending || !fill_fetch_ready || fill_source!==NEW_BACKING || fill_extent!==11'd64)
            $fatal(1,"clean fill lost its captured extent");
        packet(1,1);
        expect_events(0,0,0,0,0,0);
        tick();
        packet(0,1);reply=1;
        expect_events(0,0,1,0,0,0); // Premature success cannot finish a staged prefix.
        tick();
        packet(1,1);reply=1;wait_live=1;wait_commit=1;service_budget=13;
        expect_events(0,1,1,0,0,0);
        expect_service(0,13,0,1,0,0);
        tick();
        expect_resident(0,2,OLD_BACKING);
        wait_live=1;wait_commit=1;service_budget=0;
        expect_service(32,0,1,1,0,0);
        tick();
        wait_live=1;wait_commit=1;
        expect_service(32,32,-1,1,0,0);
        tick();
        wait_live=1;
        expect_service(19,19,-1,1,1,0); // Mode T withholds publication.
        tick();
        expect_resident(0,2,OLD_BACKING);
        wait_live=1;wait_commit=1;service_budget=0;
        expect_service(0,0,-1,1,1,1);
        tick();
        expect_resident(1,2,NEW_BACKING);

        // A malformed inbound error leaves the fill live with no dirty work.
        launch(FILL_MISS,4'd6,0);
        packet(0,2);reply=1;reply_error=1;reply_confirmed=32;
        expect_events(0,0,1,0,0,0);
        tick();
        reply=1;reply_error=1;reply_confirmed=0;
        expect_events(0,1,0,0,0,0);
        if(!wait_error || wait_ready)$fatal(1,"clean fill error was not exposed");
        tick();
        drop_terminal();
        expect_resident(1,2,NEW_BACKING);

        dirty[VICTIM]=1;
        launch(FILL_MISS,4'd6,1);
        packet(0,2);progress=1;progress_confirmed=32;writeback_ready=0;discard=1;
        expect_offer(VICTIM,0,LOCAL_BASE,NEW_BACKING,0);
        expect_events(0,0,0,0,0,0);
        expect_next(1,VICTIM,0,LOCAL_BASE);
        if(fill_fetch_ready || discard_accept)$fatal(1,"pending dirty fill bypassed its writeback");
        tick();
        progress=1;progress_confirmed=32;reply=1;reply_error=1;reply_confirmed=32;
        expect_events(1,1,0,0,0,32);
        expect_next(0,0,0,0);
        tick();
        wait_live=1;wait_commit=1;
        #1;
        if(!terminal || !failed || writeback_confirmed!=32 || !dirty[VICTIM] ||
           consume_accept || fill_slice_valid || !wait_error)$fatal(1,"lost partial victim failure");
        tick();
        start=1;
        #1;
        if(start_ready || start_accept)$fatal(1,"failed tag reused without discard");
        tick();
        expect_resident(1,2,NEW_BACKING);
        discard=1;
        launch(FILL_MISS,4'd6,1);
        if(writeback_confirmed!=0 || !pending)$fatal(1,"discard/reuse carried over the old prefix");
        progress=1;progress_confirmed=32;
        expect_events(1,0,0,0,0,32);
        expect_next(1,VICTIM,32,LOCAL_BASE+32);
        tick();
        progress=1;progress_confirmed=64;packet(0,2);
        expect_offer(VICTIM,32,LOCAL_BASE+32,NEW_BACKING+32,1);
        expect_events(1,0,1,1,32,64);
        expect_next(0,0,0,0);
        tick();
        if(dirty[VICTIM])$fatal(1,"confirmed victim stayed dirty");
        packet(1,2);reply=1;
        expect_events(0,1,1,0,64,64);
        expect_service(0,0,-1,2,0,0);
        tick();
        wait_live=1;wait_commit=1;
        expect_service(32,32,0,2,0,0);
        tick();
        expect_resident(1,2,NEW_BACKING);
        wait_live=1;wait_commit=1;
        expect_service(32,32,1,2,1,1);
        tick();
        expect_resident(2,2,OLD_BACKING);

        // Failed new data cannot roll back a fully written victim or replace it.
        dirty[VICTIM]=1;
        launch(FILL_MISS,4'd6,1);
        for(integer part=0;part<2;part=part+1)begin
            progress=1;progress_confirmed=64'd32*(64'(part)+64'd1);
            expect_events(1,0,0,part==1,64'(32*part),progress_confirmed);
            tick();
        end
        packet(0,3);reply=1;reply_error=1;reply_confirmed=64;wait_live=1;wait_commit=1;
        expect_events(0,1,1,0,64,64);
        if(!wait_error || dirty[VICTIM] || consume_accept || fill_slice_valid)$fatal(1,"dirty error was rolled back");
        tick();
        drop_terminal();
        expect_resident(2,2,OLD_BACKING);

        // Flush preserves residency and clears sparse entries in ascending order.
        start_flush_dirty=0;start_flush_dirty[0]=1;start_flush_dirty[ENTRIES/2]=1;
        start_flush_dirty[ENTRIES-1]=1;
        dirty=start_flush_dirty;
        launch(FLUSH,4'd6,0);
        start_flush_dirty=0;
        for(integer row=0;row<3;row=row+1)begin
            for(integer part=0;part<2;part=part+1)begin
                integer way,prefix;
                way=row==0 ? 0 : row==1 ? ENTRIES/2 : ENTRIES-1;
                prefix=64*row+32*part;
                progress_confirmed=64'(prefix+32);
                if(row==2 && part==1)begin
                    reply=1;wait_live=1;wait_commit=1;
                end else progress=1;
                expect_offer(ENTRY_BITS'(way),10'(32*part),LOCAL_BASE+64'(64*way+32*part),0,1);
                expect_events(progress,reply,0,part==1,64'(prefix),progress_confirmed);
                if(reply && (!consume_accept || publish_fill))$fatal(1,"flush did not consume its last beat");
                tick();
            end
        end
        if(dirty!=0 || allocated)$fatal(1,"flush did not clear all confirmed entries");
        expect_resident(2,2,OLD_BACKING);

        start_flush_dirty=0;start_flush_dirty[0]=1;start_flush_dirty[ENTRIES-1]=1;
        dirty=start_flush_dirty;
        launch(FLUSH,4'd6,0);
        for(integer part=0;part<3;part=part+1)begin
            progress=1;progress_confirmed=64'd32*(64'(part)+64'd1);
            reply=part==2;reply_error=reply;reply_confirmed=progress_confirmed;
            expect_events(1,reply,0,part==1,64'(32*part),progress_confirmed);
            tick();
        end
        if(!failed || writeback_confirmed!=96 || dirty[0] || !dirty[ENTRIES-1])
            $fatal(1,"flush failure lost a partial line or restored a confirmed one");
        drop_terminal();
        expect_resident(2,2,OLD_BACKING);

        // A wait can time out after private service because its grant was
        // insufficient. Dropping the completed tag leaves the old line intact.
        launch(FILL_MISS,4'd6,0);
        for(integer part=0;part<2;part=part+1)begin
            packet(part,3);reply=part==1;
            expect_events(0,reply,1,0,0,0);
            tick();
        end
        wait_live=1;wait_commit=1;service_budget=0;
        expect_service(32,0,0,3,0,0);
        tick();
        drop_terminal();
        expect_resident(2,2,OLD_BACKING);

        // Every payload row of a maximum-size fill reaches the publication.
        launch(FILL_MISS,4'd10,0);
        for(integer part=0;part<32;part=part+1)begin
            packet(part,3);reply=part==31;
            expect_events(0,reply,1,0,0,0);
            tick();
        end
        expect_resident(2,2,OLD_BACKING);
        for(integer part=0;part<32;part=part+1)begin
            wait_live=1;wait_commit=1;
            expect_service(32,32,part,3,part==31,part==31);
            tick();
        end
        expect_resident(3,32,NEW_BACKING);
        if(published!=3 || allocated)$fatal(1,"unexpected publication count %0d",published);
        $display("PASS: cache transactions (%0d entries, %0d boundaries)",ENTRIES,cycle);
        $finish;
    end
endmodule
