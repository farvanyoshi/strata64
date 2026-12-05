module tb_sc_lookup #(
    parameter integer LOCAL_BYTES=524288,
    parameter integer ENTRY_BITS=11
);
    localparam [2:0] LOAD=0,STORE=1,FILL=2,FLUSH=3,PIN=4,UNPIN=5,INVALIDATE=6;
    localparam integer WORD_BITS=$clog2(LOCAL_BYTES/8);
    localparam integer FIRST_WORD=32,PEER_WORD=72;
    localparam [63:0] PEER=64'h1000_0000_0000_0040;
    localparam [63:0] FIRST_DATA=64'ha1b2_c3d4_5566_7788,PEER_DATA=64'hffee_ddcc_bbaa_9988;
    localparam [63:0] HIT_TAINT=~((64'd1<<26) | (64'd1<<57));
    reg clk=0,reset=1,advance=1,accept_bundle=1;
    reg configure=0,config_standalone=1,config_poison=0,core_quiet=1,config_owned=1;
    reg [63:0] config_base=0,config_word=0;
    wire config_candidate_enabled,config_accepted;
    wire [21:0] config_candidate_bytes;
    wire [4:0] config_cause;
    wire [63:0] active_base;
    wire [3:0] active_line_shift,active_set_shift;
    wire [2:0] active_ways;
    wire active_lru;
    wire [11:0] active_entries;
    wire [21:0] active_bytes;
    wire quiet,pending,any_dirty,any_pinned;
    reg [1:0] probe_active=0,probe_dword=0,probe_address_poison=0,probe_store_poison=0;
    reg [1:0] probe_epoch_permitted=3;
    reg [5:0] probe_kind=0;
    reg [127:0] probe_addresses=0,probe_store_data=0;
    reg [11:0] probe_scalar=0;
    reg [7:0] probe_predicate=0;
    reg [1:0] probe_tags=0;
    reg [9:0] probe_local_causes=0,probe_remote_causes=0;
    wire [9:0] probe_causes;
    wire [1:0] probe_address_valid;
    wire [127:0] probe_fault_addresses;
    wire [21:0] probe_sets,probe_global_bytes;
    wire [127:0] probe_global_starts,probe_lease_bases;
    wire [43:0] probe_lease_bytes;
    wire [1:0] probe_lease_write;
    wire [7:0] probe_regions;
    wire [1:0] probe_hits,probe_victim_resident,probe_victim_dirty;
    wire [3:0] probe_victim_ways;
    wire [21:0] probe_victim_entries;
    wire [127:0] probe_victim_local,probe_victim_backing;
    wire [15:0] probe_ranks;
    wire [3:0] probe_heads;
    reg [1:0] transfer_ready=3,consume=0;
    wire [1:0] transfer_issue;
    reg fill_install=0,writeback_clear=0;
    reg [ENTRY_BITS-1:0] fill_set=0,writeback_entry=0,scan_entry=0;
    reg [1:0] fill_way=0;
    reg [63:0] fill_backing=0;
    wire [63:0] scan_backing;
    wire [2:0] scan_flags;
    wire [(1<<ENTRY_BITS)-1:0] dirty_entries;
    wire [1:0] local_read;
    wire [127:0] local_read_address;
    reg [127:0] local_read_word;
    wire [1:0] retire,retire_miss,retire_scalar_write,retire_predicate_write,retire_store;
    wire [11:0] retire_scalar;
    wire [7:0] retire_predicate,retire_store_bytes;
    wire [127:0] retire_address,retire_value;
    wire unused_observation_bits = &{1'b0,active_base,active_line_shift,active_set_shift,active_lru,
        active_entries,probe_sets,probe_global_bytes[21:11],probe_global_starts[127:64],
        probe_regions[7:4],probe_lease_bases[127:64],probe_lease_bytes[43:22],
        probe_victim_resident[1],probe_victim_dirty,probe_victim_ways[3:2],probe_victim_entries[21:11],
        probe_victim_local[127:64],probe_victim_backing,probe_ranks[15:8],probe_heads,
        probe_fault_addresses[127:64]};

    strata_sc_lookup #(.LOCAL_BYTES(LOCAL_BYTES),.ENTRY_BITS(ENTRY_BITS)) dut(.*);

    reg [63:0] words[0:LOCAL_BYTES/8-1];
    reg [63:0] scalar_state[0:63],poison,act;
    reg [15:0] predicates;
    integer cycle=0;
    always @(posedge clk)begin
        if(reset)begin
            predicates<=16'hffff;poison<=~64'd0;act<=~64'd0;local_read_word<=0;
            for(integer regno=0;regno<64;regno=regno+1)scalar_state[regno]<=64'(regno);
        end else begin
            for(integer lane=0;lane<2;lane=lane+1)begin
                // An accepted synchronous read intentionally samples the old
                // SRAM word if a retiring store writes it on the same edge.
                if(local_read[lane])
                    local_read_word[lane*64 +:64]<=words[local_read_address[lane*64+3 +:WORD_BITS]];
                if(retire_store[lane])begin
                    if(retire_store_bytes[lane*4 +:4]==8)
                        words[retire_address[lane*64+3 +:WORD_BITS]]<=retire_value[lane*64 +:64];
                    else if(retire_address[lane*64+2])
                        words[retire_address[lane*64+3 +:WORD_BITS]][63:32]<=retire_value[lane*64 +:32];
                    else
                        words[retire_address[lane*64+3 +:WORD_BITS]][31:0]<=retire_value[lane*64 +:32];
                end
                if(retire_predicate_write[lane])
                    predicates[retire_predicate[lane*4 +:4]]<=retire_miss[lane];
                if(retire_scalar_write[lane])begin
                    scalar_state[retire_scalar[lane*6 +:6]]<=retire_value[lane*64 +:64];
                    poison[retire_scalar[lane*6 +:6]]<=0;
                    act[retire_scalar[lane*6 +:6]]<=0;
                end
            end
        end
    end

    task automatic tick;
        #1;clk=1;#1;clk=0;#1;
        if(advance && !reset)cycle=cycle+1;
    endtask

    task automatic faults(input [4:0] low,high);
        #1;
        if(probe_causes!=={high,low})
            $fatal(1,"wrong proposal causes at c%0d: %0d, %0d",cycle,probe_causes[4:0],probe_causes[9:5]);
    endtask

    task automatic publish_at_four(input integer issued);
        for(integer distance=1;distance<4;distance=distance+1)begin
            if(cycle!=issued+distance || retire!=0 || !pending || quiet)
                $fatal(1,"lookup became visible early at c%0d after c%0d",cycle,issued);
            tick();
        end
        if(cycle!=issued+4 || pending || !quiet || retire==0)
            $fatal(1,"lookup missed its c+4 boundary after c%0d",issued);
    endtask

    task automatic install_line(input [ENTRY_BITS-1:0] set_id,input [1:0] way_id,input [63:0] source);
        fill_install=1;fill_set=set_id;fill_way=way_id;fill_backing=source;
        tick();fill_install=0;#1;
    endtask

    task automatic configure_cache(input [63:0] base,word);
        config_base=base;config_word=word;configure=1;#1;
        if(!config_accepted || config_cause!=0 || config_candidate_enabled!=(word!=0))
            $fatal(1,"unexpected configuration rejection at c%0d",cycle);
        if(word!=0 && config_candidate_bytes==0)$fatal(1,"empty enabled ownership footprint");
        tick();configure=0;#1;
    endtask

    integer issued;
    initial begin
        tick();reset=0;
        probe_active=1;probe_address_poison=1;
        faults(7,0);
        probe_active=0;probe_address_poison=0;
        configure_cache(256,64'he16);
        if(active_bytes!=384 || active_ways!=3)$fatal(1,"configuration lost its three-way footprint");
        probe_active=1;probe_addresses=2;
        faults(1,0);
        if(probe_address_valid!=1 || probe_fault_addresses[63:0]!=2 || local_read!=0)
            $fatal(1,"misalignment on a miss did not report the raw address");
        probe_local_causes=7;
        faults(7,0);
        if(probe_fault_addresses[63:0]!=256)$fatal(1,"local ownership fault lost its set base");
        probe_local_causes=0;probe_addresses=128'h2000_0000_0000_0000;probe_remote_causes=7;
        faults(7,0);
        if(probe_regions[3:0]!=2 || probe_fault_addresses[63:0]!=64'h2000_0000_0000_0000)
            $fatal(1,"remote ownership fault lost its backing address");
        probe_remote_causes=0;probe_active=0;
        words[FIRST_WORD]=FIRST_DATA;words[PEER_WORD]=PEER_DATA;
        install_line(1,0,PEER+128);install_line(1,1,PEER+256);install_line(1,2,PEER);

        probe_active=1;probe_kind={LOAD,FILL};probe_addresses=0;
        transfer_ready=2;
        faults(7,0);
        if(transfer_issue!=0)$fatal(1,"unavailable fabric accepted a fill");
        tick();transfer_ready=3;
        faults(0,0);
        if(transfer_issue!=1 || probe_hits[0] || probe_victim_resident[0] ||
                probe_sets[10:0]!=0 || probe_victim_ways[1:0]!=0 || probe_victim_entries[10:0]!=0 ||
                probe_lease_bases[63:0]!=256 || probe_lease_bytes[21:0]!=192 ||
                probe_global_bytes[10:0]!=64 || probe_global_starts[63:0]!=0 || probe_lease_write!=2'b01 ||
                probe_victim_local[63:0]!=256)
            $fatal(1,"fill allocation metadata differs");
        tick();
        probe_kind={LOAD,LOAD};probe_addresses={PEER,64'd4};probe_active=3;
        probe_dword=2;probe_scalar={6'd57,6'd26};probe_predicate={4'd3,4'd2};
        faults(7,0);
        if(local_read!=0)$fatal(1,"leased set did not cancel both lanes");
        // The consuming fill is visible to the current pre-issue probe.
        consume=1;fill_install=1;fill_set=0;fill_way=0;fill_backing=0;
        faults(0,0);
        if(local_read!=3 || probe_hits!=3 || local_read_address!={64'd576,64'd260} ||
                probe_ranks[7:0]!=8'hd2)
            $fatal(1,"two independent loads missed fill bypass or physical way mapping");
        issued=cycle;tick();
        consume=0;fill_install=0;probe_active=0;probe_scalar=0;probe_predicate=0;
        advance=0;tick();advance=1;#1;
        publish_at_four(issued);
        advance=0;#1;
        if(retire!=0)$fatal(1,"unmodeled time published a due lookup");
        tick();advance=1;#1;
        if(retire!=3 || retire_miss!=0 || retire_scalar_write!=3 || retire_predicate_write!=3 ||
                retire_scalar!={6'd57,6'd26} || retire_predicate!={4'd3,4'd2} ||
                retire_value!={PEER_DATA,64'h0000_0000_a1b2_c3d4})
            $fatal(1,"load hit data or physical destinations differ");
        tick();
        if(predicates!==16'hfff3 || poison!==HIT_TAINT || act!==HIT_TAINT)
            $fatal(1,"load hit was not committed");

        probe_active=1;probe_addresses={64'd0,64'd192};probe_scalar={6'd0,6'd42};probe_predicate=8'h02;
        faults(0,0);
        if(local_read!=0 || probe_hits[0])$fatal(1,"load miss read local data");
        issued=cycle;tick();probe_active=0;#1;publish_at_four(issued);
        // A store with poisoned data faults even though its line is absent.
        // The older miss still publishes pMiss, preserving its destination.
        probe_active=3;probe_kind={STORE,LOAD};probe_addresses={64'd192,64'd0};probe_store_poison=2;
        faults(0,3);
        if(local_read!=0 || retire!=1 || retire_miss!=1 || retire_scalar_write!=0 || retire_store!=0)
            $fatal(1,"bundle cancellation hid an older miss or admitted a local read");
        tick();
        if(scalar_state[42]!==64'd42 || poison!==HIT_TAINT || act!==HIT_TAINT ||
                predicates!==16'hfff7 || !quiet)
            $fatal(1,"load miss modified scalar state or fault acquired a resource");
        probe_store_poison=0;probe_kind={LOAD,LOAD};probe_addresses={64'd128,64'd0};
        faults(7,7);
        if(local_read!=0)$fatal(1,"same set accepted parallel issue");
        probe_addresses={PEER,64'd0};accept_bundle=0;
        faults(0,0);
        if(local_read!=0)$fatal(1,"enclosing bundle fault admitted a cache read");
        tick();accept_bundle=1;

        probe_kind={STORE,LOAD};probe_addresses={64'd192,64'd0};
        probe_scalar=0;probe_predicate={4'd4,4'd0};
        faults(0,0);
        if(local_read!=1 || probe_hits!=1)$fatal(1,"store miss accessed local SRAM");
        issued=cycle;tick();probe_active=0;#1;publish_at_four(issued);
        if(retire!=3 || retire_miss!=2 || retire_scalar_write!=0 ||
                retire_store!=0 || retire_predicate_write!=2 || any_dirty)
            $fatal(1,"store miss changed data, or a hardwired destination was written");
        tick();

        probe_active=3;
        probe_kind={STORE,STORE};probe_addresses={PEER,64'd4};
        probe_store_data={64'h0123_4567_89ab_cdef,64'hffff_ffff_dead_beef};
        probe_predicate={4'd3,4'd2};
        faults(0,0);
        issued=cycle;tick();probe_active=0;#1;
        if(any_dirty || words[FIRST_WORD]!==FIRST_DATA || words[PEER_WORD]!==PEER_DATA)
            $fatal(1,"a store escaped its publication boundary");
        publish_at_four(issued);
        probe_active=3;probe_kind={LOAD,LOAD};probe_addresses={64'd0,PEER};probe_dword=3;
        probe_scalar={6'd8,6'd9};
        faults(0,0);
        if(retire_store!=3 || local_read!=3 || dirty_entries[5:0]!=6'b100001 ||
                retire_store_bytes!={4'd8,4'd4} || retire_address!={64'd576,64'd260} ||
                words[FIRST_WORD]!==FIRST_DATA || words[PEER_WORD]!==PEER_DATA)
            $fatal(1,"parallel store publication or earliest same-set reuse differs");
        issued=cycle;tick();probe_active=0;#1;
        if(local_read_word!={FIRST_DATA,PEER_DATA})
            $fatal(1,"test SRAM failed to expose old bytes");
        publish_at_four(issued);
        if(retire_scalar_write!=3 || retire_value!={64'hdead_beef_5566_7788,64'h0123_4567_89ab_cdef})
            $fatal(1,"same-boundary forwarding lost bytes or routed the wrong store");
        tick();

        install_line(0,1,128);
        probe_active=1;probe_kind={LOAD,PIN};probe_addresses=0;
        faults(0,0);
        if(any_pinned)$fatal(1,"pin escaped issue boundary");
        tick();
        probe_addresses=128;faults(7,0);
        probe_kind={LOAD,INVALIDATE};probe_addresses=0;faults(7,0);
        // Confirmed writeback clears dirty while retaining the pin and tag.
        writeback_clear=1;writeback_entry=0;
        faults(7,0);
        if(scan_flags!=3'b101 || scan_backing!=0)$fatal(1,"writeback destroyed pinned metadata");
        tick();writeback_clear=0;
        probe_kind={LOAD,UNPIN};
        faults(0,0);tick();
        probe_kind={LOAD,INVALIDATE};
        faults(0,0);tick();probe_active=0;#1;
        if(scan_flags!=0 || any_pinned)$fatal(1,"unpin/invalidate did not release the tag");

        probe_active=1;probe_kind={LOAD,FLUSH};probe_addresses=~128'b0;probe_address_poison=1;
        faults(0,0);
        if(transfer_issue!=1 || probe_lease_bases[63:0]!=256 ||
                probe_lease_bytes[21:0]!=384 || probe_lease_write[0])
            $fatal(1,"flush did not claim the entire configured range");
        tick();
        probe_kind={LOAD,LOAD};probe_addresses=0;probe_address_poison=0;faults(7,0);
        writeback_clear=1;writeback_entry=ENTRY_BITS'(5);consume=1;probe_active=0;
        tick();writeback_clear=0;consume=0;#1;
        if(any_dirty || dirty_entries!=0 || !quiet)$fatal(1,"clean consuming flush left resources");

        // Exercise the highest live set, tag, and local word in both sizes.
        configure_cache(0,LOCAL_BYTES==524288 ? 64'h8b8 : 64'h846);
        if(active_bytes!=22'(LOCAL_BYTES) || active_entries!=12'(1<<ENTRY_BITS))
            $fatal(1,"tail configuration did not cover full capacity");
        install_line(ENTRY_BITS'((1<<ENTRY_BITS)-1),0,
            64'(LOCAL_BYTES)-(LOCAL_BYTES==524288 ? 64'd256 : 64'd64));
        words[LOCAL_BYTES/8-1]=64'hface_cafe_feed_beef;
        probe_active=1;probe_addresses={64'b0,64'(LOCAL_BYTES)-64'd8};probe_dword=1;probe_scalar=12'd31;
        faults(0,0);
        if(local_read!=1 || local_read_address[63:0]!=64'(LOCAL_BYTES)-64'd8)
            $fatal(1,"highest physical word did not issue");
        issued=cycle;tick();probe_active=0;#1;publish_at_four(issued);
        if(retire_value[63:0]!=64'hface_cafe_feed_beef)$fatal(1,"highest physical word mismatch");
        tick();
        configure_cache(0,0);
        $display("PASS: two cache probes, exact c+4 retire, forwarding and fault atomicity (%0d entries)",1<<ENTRY_BITS);
        $finish;
    end
endmodule
