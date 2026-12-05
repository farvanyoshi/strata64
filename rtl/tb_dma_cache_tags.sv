module tb_dma_cache_tags #(
    parameter integer CACHE_ENTRIES=8,
    localparam integer ENTRY_BITS=$clog2(CACHE_ENTRIES)
);
    localparam [63:0] CACHE_BASE=64'h200,OLD_BACKING=64'h1000_0000_0000_0100;
    localparam [63:0] NEW_BACKING=64'h9000,DIR_BACKING=64'h8000;
    reg clk=0,reset=1;
    reg command=0,command_tag=0,command_stage=0,command_put=0,command_copy=0,command_cache=0;
    wire command_list=0;
    reg [63:0] command_source=0,command_destination=0,command_bytes=0;
    wire [63:0] command_rows=1,command_width=0,command_list_bytes=0;
    reg ingress=0,ingress_tag=0,reply=0,reply_tag=0,reply_error=0;
    reg [127:0] ingress_generation=0,reply_generation=0;
    reg [63:0] ingress_offset=0,reply_confirmed=0;
    reg [255:0] ingress_data=0;
    reg progress=0,progress_tag=0;
    wire read_ready=1;
    reg [127:0] progress_generation=0;
    reg [63:0] progress_confirmed=0;
    reg wait_start=0,wait_tag=0,wait_timed=0,wait_advance=1;
    reg [63:0] wait_budget=1;
    wire list_read_ready=0,list_ack=0,list_ack_tag=0;
    wire [63:0] list_read_data=0,list_ack_index=0;
    wire [127:0] list_ack_generation=0;
    reg [1:0] cache_kind=0;
    wire [3:0] cache_line_shift=4'd6;
    reg [ENTRY_BITS-1:0] cache_victim_entry=0;
    reg cache_victim_dirty=0,cache_read_grant=1;
    reg [63:0] cache_victim_backing=0,cache_lease_base=0,cache_lease_bytes=0;
    reg [CACHE_ENTRIES-1:0] cache_dirty_entries=0;

    wire command_ready,command_bad_address,command_stage_conflict;
    wire [63:0] bad_address;
    wire [127:0] command_generation,command_sequence,active_generation;
    wire ingress_accept,reply_accept,quiet;
    wire [1:0] lease_valid,lease_writes,list_leases;
    wire [127:0] lease_bases,lease_sizes,list_bases,list_sizes;
    wire wait_admissible,waiting,wait_error,wait_deadline,publish,active_wait_tag;
    wire service_valid,service_stage,service_cache;
    wire [63:0] service_base,service_address,service_source,service_extent;
    wire [5:0] service_bytes;
    wire [255:0] service_data;
    wire progress_accept,read_next,offer_valid,offer_tag,offer_copy,offer_cache;
    wire [63:0] read_address,offer_address,offer_offset,offer_source;
    wire [127:0] offer_generation,external_confirmed;
    wire [5:0] read_bytes,offer_bytes,external_commit_bytes;
    wire list_read_next,list_ack_accept,list_offer_valid,list_offer_tag,list_offer_bad;
    wire [127:0] list_offer_generation,external_confirmed_blocks;
    wire [63:0] list_read_address,list_offer_index,list_offer_address;
    wire cache_requires_fabric,cache_read_valid,cache_fetch_valid,cache_clear_dirty,cache_publish;
    wire [ENTRY_BITS-1:0] cache_read_entry,cache_publish_entry;
    wire [63:0] cache_read_address,cache_fetch_source;
    wire [9:0] cache_read_offset;
    wire [10:0] cache_fetch_extent;
    wire cache_read_next_valid,cache_read_next_tag;
    wire [127:0] cache_read_next_generation;
    wire [ENTRY_BITS-1:0] cache_read_next_entry;
    wire [63:0] cache_read_next_address;
    wire [9:0] cache_read_next_offset;
    reg readback_valid,readback_tag;
    reg [127:0] readback_generation;
    reg [ENTRY_BITS-1:0] readback_entry;
    reg [63:0] readback_address,cache_read_backing;
    reg [9:0] readback_offset;
    // Model a synchronous directory/data read. Every write beat depends on
    // the identity captured on the previous edge, including its generation.
    always @(posedge clk)begin
        readback_valid<=!reset && cache_read_next_valid;
        if(cache_read_next_valid)begin
            readback_tag<=cache_read_next_tag;
            readback_generation<=cache_read_next_generation;
            readback_entry<=cache_read_next_entry;
            readback_address<=cache_read_next_address;
            readback_offset<=cache_read_next_offset;
            cache_read_backing<=DIR_BACKING+(64'(cache_read_next_entry)<<6);
        end
    end
    wire cache_read_ready=cache_read_grant && readback_valid && cache_read_valid &&
        {readback_tag,readback_generation,readback_entry,readback_address,readback_offset}==
        {offer_tag,offer_generation,cache_read_entry,cache_read_address,cache_read_offset};
    wire unused_outputs=&{1'b0,command_stage_conflict,bad_address,list_leases,list_bases,list_sizes,
        list_read_next,list_ack_accept,list_offer_valid,list_offer_tag,list_offer_bad,list_offer_generation,
        list_read_address,list_offer_index,list_offer_address,external_confirmed_blocks,offer_source};

    strata_dma_cache_tags #(.LOCAL_BYTES(524288),.STAGE_BYTES(256),.CACHE_ENTRIES(CACHE_ENTRIES)) dut(.*);

    integer cycle=0;
    task automatic tick;
        #2;clk=1;#2;clk=0;
        command=0;wait_start=0;ingress=0;reply=0;reply_error=0;progress=0;cache_read_grant=1;
        cycle=cycle+1;
        #1;
    endtask

    task automatic cache_next(
        input bit valid,tag,input [127:0] generation,
        input [ENTRY_BITS-1:0] entry,input [9:0] offset
    );
        reg [63:0] address;
        address=valid ? CACHE_BASE+(64'(entry)<<6)+64'(offset) : 0;
        #1;
        if({cache_read_next_valid,cache_read_next_tag,cache_read_next_generation,
            cache_read_next_entry,cache_read_next_address,cache_read_next_offset}
           !=={valid,tag,generation,entry,address,offset})
            $fatal(1,"cycle %0d wrong next cache read %b:%b:%0d:%0d:%h:%0d",
                cycle,cache_read_next_valid,cache_read_next_tag,cache_read_next_generation,
                cache_read_next_entry,cache_read_next_address,cache_read_next_offset);
    endtask
    task automatic fresh;
        reset=1;tick();
        reset=0;
    endtask

    task automatic normal(
        input bit tag,put,stage,copy,input [63:0] source,destination,bytes
    );
        command=1;command_tag=tag;command_cache=0;command_put=put;
        command_stage=stage;command_copy=copy;
        command_source=source;command_destination=destination;command_bytes=bytes;
    endtask

    task automatic cache(
        input bit tag,input [1:0] kind,input [ENTRY_BITS-1:0] victim,input bit dirty
    );
        command=1;command_tag=tag;command_cache=1;command_put=0;command_stage=0;command_copy=0;
        cache_kind=kind;cache_victim_entry=victim;cache_victim_dirty=dirty;
        cache_victim_backing=OLD_BACKING;
        cache_lease_base=CACHE_BASE;cache_lease_bytes=256;
        command_destination=kind==2'd2 ? CACHE_BASE : CACHE_BASE+(64'(victim)<<6);
        command_source=NEW_BACKING;command_bytes=0;
    endtask

    task automatic check_launch(input [127:0] generation,sequence_number);
        #1;
        if(!command_ready || command_bad_address || command_generation!==generation || command_sequence!==sequence_number)
            $fatal(1,"cycle %0d allocation tag %b gen=%0d seq=%0d ready=%b",
                cycle,command_tag,command_generation,command_sequence,command_ready);
    endtask

    task automatic begin_wait(input bit tag,timed,input [63:0] budget);
        wait_start=1;wait_tag=tag;wait_timed=timed;wait_budget=budget;
        #1;
        if(!wait_admissible)$fatal(1,"cycle %0d wait tag %b refused",cycle,tag);
    endtask

    task automatic packet(input bit tag,input [127:0] generation,input [63:0] offset,input [7:0] data);
        ingress=1;ingress_tag=tag;ingress_generation=generation;
        ingress_offset=offset;ingress_data={32{data}};
    endtask
    task automatic progress_at(input bit tag,input [127:0] generation,input [63:0] bytes);
        progress=1;progress_tag=tag;progress_generation=generation;progress_confirmed=bytes;
    endtask
    task automatic response(input bit tag,input [127:0] generation,input bit failure,input [63:0] bytes);
        reply=1;reply_tag=tag;reply_generation=generation;reply_error=failure;reply_confirmed=bytes;
    endtask

    task automatic events(
        input bit beat,moved,terminal,cleared,input [5:0] committed
    );
        #1;
        if({ingress_accept,progress_accept,reply_accept,cache_clear_dirty}!==
           {beat,moved,terminal,cleared} || external_commit_bytes!==committed)
            $fatal(1,"cycle %0d wrong accepted events ingress=%b progress=%b reply=%b clear=%b commit=%0d",
                cycle,ingress_accept,progress_accept,reply_accept,cache_clear_dirty,external_commit_bytes);
    endtask

    task automatic slice(input [63:0] base,address,input [5:0] bytes,input [7:0] data,input bit cache_slice);
        #1;
        if(!service_valid || service_base!==base || service_address!==address || service_bytes!==bytes ||
           service_data!=={32{data}} || service_cache!==cache_slice)
            $fatal(1,"cycle %0d wrong wait service at %h width %0d",cycle,service_address,service_bytes);
    endtask

    task automatic cache_offer(
        input bit tag,grant,input [ENTRY_BITS-1:0] entry,input [9:0] offset,
        input [63:0] remote,address_prefix
    );
        #1;
        if(!cache_read_valid || !offer_cache || offer_copy || read_next ||
           offer_tag!==tag || offer_generation!==128'd1 || offer_valid!==grant ||
           offer_address!==remote || offer_offset!==address_prefix ||
           cache_read_entry!==entry || cache_read_offset!==offset ||
           cache_read_address!==CACHE_BASE+(64'(entry)<<6)+64'(offset) ||
           offer_bytes!==(grant ? 6'd32 : 6'b0))
            $fatal(1,"cycle %0d wrong cache offer, tag %b entry %0d offset %0d ready %b",
                cycle,offer_tag,cache_read_entry,cache_read_offset,offer_valid);
    endtask

    initial begin
        fresh();
        normal(0,0,0,0,64'h80,64'h40,33);
        check_launch(1,1);tick();
        cache_dirty_entries='0;cache_dirty_entries[1]=1;cache_dirty_entries[3]=1;
        cache(1,2,0,0);
        packet(0,1,0,8'h11);
        check_launch(1,2);events(1,0,0,0,0);
        if(!cache_requires_fabric)$fatal(1,"dirty flush requires a response");
        cache_next(0,0,0,0,0);
        tick();
        if(lease_valid!=2'b11 || !lease_writes[0] || lease_bases[63:0]!=64'h40 ||
           lease_sizes[63:0]!=33)$fatal(1,"mixed launch lost the ordinary inbound lease");

        packet(0,1,32,8'h22);response(0,1,0,0);progress_at(1,1,32);
        begin_wait(0,0,1);
        events(1,0,1,0,0);
        if(cache_read_valid)$fatal(1,"younger cache bypassed ordinary receive");
        cache_next(1,1,1,1,0);
        tick();
        progress_at(1,1,32);
        cache_offer(1,0,1,0,DIR_BACKING+64,0);
        slice(64'h40,64'h40,32,8'h11,0);events(0,0,0,0,0);
        tick();
        progress_at(1,1,32);
        begin_wait(1,0,1);
        cache_offer(1,0,1,0,DIR_BACKING+64,0);
        slice(64'h40,64'h60,1,8'h22,0);events(0,0,0,0,0);
        if(!publish || cache_publish || active_wait_tag)$fatal(1,"ordinary wait lost its final byte");
        tick();
        if(lease_valid!=2'b10 || lease_writes[1] || lease_bases[127:64]!=CACHE_BASE)
            $fatal(1,"flush lease lost or exposed as writable");

        normal(0,0,0,0,0,CACHE_BASE+64,16);
        progress_at(1,1,31);
        cache_offer(1,1,1,0,DIR_BACKING+64,0);events(0,0,0,0,0);
        if(command_ready)$fatal(1,"ordinary write crossed flush lease");
        cache_next(1,1,1,1,0);
        tick();
        progress_at(1,1,32);events(0,1,0,0,32);cache_next(1,1,1,1,32);tick();
        progress_at(1,1,64);cache_offer(1,1,1,32,DIR_BACKING+96,32);
        events(0,1,0,1,32);cache_next(1,1,1,3,0);tick();
        progress_at(1,1,96);cache_read_grant=0;
        cache_offer(1,0,3,0,DIR_BACKING+192,64);events(0,0,0,0,0);cache_next(1,1,1,3,0);tick();
        progress_at(1,1,96);events(0,1,0,0,32);cache_next(1,1,1,3,32);tick();
        response(1,1,0,0);
        normal(1,0,1,0,64'h80,0,4);
        cache_offer(1,1,3,32,DIR_BACKING+224,96);events(0,0,1,1,32);
        check_launch(2,3);
        if(!publish || cache_publish || external_confirmed[127:64]!=96 || active_generation!=1)
            $fatal(1,"flush final reply did not retire its old generation");
        cache_next(0,0,0,0,0);
        tick();

        packet(1,1,0,8'h33);response(1,1,0,0);
        events(0,0,0,0,0);tick();
        packet(1,2,0,8'h44);response(1,2,0,0);
        begin_wait(1,0,1);events(1,0,1,0,0);tick();
        cache(1,0,1,1);
        check_launch(3,4);
        if(!publish || !service_stage || service_cache || service_bytes!=4 || active_generation!=2 || cache_requires_fabric)
            $fatal(1,"same-tag staging-to-cache-hit handoff failed");
        tick();
        if(lease_valid!=2'b10 || !lease_writes[1] || lease_bases[127:64]!=CACHE_BASE ||
           lease_sizes[127:64]!=256)$fatal(1,"cache hit inherited instruction-space metadata");
        begin_wait(1,0,1);tick();
        if(!publish || service_stage || service_cache || cache_publish || active_generation!=3)
            $fatal(1,"resident fill did external or local work");
        tick();
        if(!quiet)$fatal(1,"tag resources not released");

        fresh();
        // Reuse an external-only slot for a dirty fill, then queue a younger put.
        normal(1,1,0,1,0,64'h80,0);check_launch(1,1);tick();
        begin_wait(1,0,1);tick();
        cache(1,1,2,1);check_launch(2,2);cache_next(1,1,2,2,0);tick();
        normal(0,1,0,0,64'h40,64'h7000,32);
        check_launch(1,3);
        if(read_next)$fatal(1,"younger put read while cache was oldest");
        tick();
        response(0,1,0,0);packet(1,1,0,8'h66);progress_at(1,1,32);
        events(0,0,0,0,0);
        if(!offer_valid || !offer_cache || offer_copy || offer_tag!=1 || offer_generation!=2 ||
           offer_address!=OLD_BACKING)$fatal(1,"cache inherited global-only offer or lost new generation");
        tick();
        progress_at(1,2,32);packet(1,2,0,8'h66);events(0,1,0,0,32);tick();
        progress_at(1,2,64);packet(1,2,0,8'h77);response(1,2,0,0);
        events(1,1,0,1,32);
        if(!cache_fetch_valid || cache_fetch_source!=NEW_BACKING || cache_fetch_extent!=64 ||
           offer_address!=OLD_BACKING+32)$fatal(1,"last writeback did not precede the first fill beat");
        cache_next(0,0,0,0,0);
        tick();
        begin_wait(1,1,4);packet(1,2,32,8'h88);response(1,2,0,0);
        events(1,0,1,0,0);
        if(!read_next || read_address!=64'h40 || read_bytes!=32)$fatal(1,"ordinary prefetch not advanced by cache response");
        tick();
        progress_at(0,1,32);events(0,0,0,0,0);slice(CACHE_BASE+128,CACHE_BASE+128,32,8'h77,1);tick();
        progress_at(0,1,32);events(0,0,0,0,0);slice(CACHE_BASE+128,CACHE_BASE+160,32,8'h88,1);tick();
        response(0,1,0,0);events(0,0,1,0,32);
        if(!service_cache || service_valid || publish || service_address!=CACHE_BASE+192 ||
           service_extent!=64 || service_source!=NEW_BACKING)
            $fatal(1,"timed fill failed to retain its private prefix");
        tick();
        if(!publish || !cache_publish || cache_publish_entry!=2 || service_valid || wait_deadline ||
           wait_error || active_generation!=2 || service_address!=CACHE_BASE+192)
            $fatal(1,"timed cache publication missed its boundary");
        begin_wait(0,0,1);tick();
        if(!publish || cache_publish || service_valid || active_wait_tag)$fatal(1,"put wait did not follow timed fill");
        tick();
        if(!quiet)$fatal(1,"mixed waits retained resources after success");

        fresh();
        cache(0,1,0,1);check_launch(1,1);tick();
        begin_wait(0,1,3);progress_at(0,1,32);response(0,1,1,0);
        events(0,1,0,0,32);tick();
        response(0,1,1,32);events(0,0,1,0,0);
        if(wait_error || publish)$fatal(1,"Mode T exposed error early");
        cache_next(0,0,0,0,0);
        tick();
        normal(0,0,0,0,0,64'h40,32);
        #1;
        if(command_ready || external_confirmed[63:0]!=32 || wait_error)$fatal(1,"failed prefix or tag lost");
        tick();
        if(!wait_error || wait_deadline || publish || lease_valid!=1 || quiet)
            $fatal(1,"Mode T failed wait dropped its cache lease");
        tick();
        if(!waiting || cache_publish || service_valid || !service_cache || external_confirmed[63:0]!=32)
            $fatal(1,"failed tag not retained");

        fresh();
        cache(0,1,0,0);check_launch(1,1);tick();
        begin_wait(0,1,1);packet(0,1,0,8'h99);events(1,0,0,0,0);tick();
        packet(0,1,32,8'haa);response(0,1,0,0);
        events(1,0,1,0,0);slice(CACHE_BASE,CACHE_BASE,32,8'h99,1);
        if(!wait_deadline || wait_error || cache_publish)$fatal(1,"one cycle cannot publish a 64-byte fill");
        tick();
        if(!service_cache || service_address!=CACHE_BASE+32 || service_valid || publish || quiet)
            $fatal(1,"deadline did not preserve the private cache prefix");

        fresh();
        // A tagged resident hit leaves its dirty line intact. An immediate
        // flush of that line must read the largest entry under a fresh generation.
        cache(1,0,ENTRY_BITS'(CACHE_ENTRIES-1),1);
        cache_lease_bytes=64'(64*CACHE_ENTRIES);
        check_launch(1,1);cache_next(0,0,0,0,0);tick();
        begin_wait(1,0,1);tick();
        cache_dirty_entries='0;cache_dirty_entries[CACHE_ENTRIES-1]=1;
        cache(1,2,0,0);cache_lease_bytes=64'(64*CACHE_ENTRIES);
        check_launch(2,2);cache_next(1,1,2,ENTRY_BITS'(CACHE_ENTRIES-1),0);tick();
        progress_at(1,1,32);events(0,0,0,0,0);tick();
        progress_at(1,2,32);events(0,1,0,0,32);
        cache_next(1,1,2,ENTRY_BITS'(CACHE_ENTRIES-1),32);tick();
        begin_wait(1,0,1);response(1,2,0,0);
        events(0,0,1,1,32);cache_next(0,0,0,0,0);tick();
        if(!publish || cache_publish || active_generation!=2)$fatal(1,"flush consumed the wrong generation");
        tick();
        if(!quiet)$fatal(1,"last-entry flush retained its tag");

        $display("PASS: mixed cache and DMA tags, ordered fills and flushes, synchronous read-ahead, Mode F/T, generations and failure retention");
        $finish;
    end
endmodule
