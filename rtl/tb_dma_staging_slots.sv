module tb_dma_staging_slots;
    localparam integer LOCAL_BYTES=128;
    localparam integer STAGE_BYTES=260;
    localparam [63:0] SHARED_SOURCE=64'h1000_0000_0000_0003;

    reg clk=0,reset=1;
    reg command=0,command_tag=0,command_stage=0,command_put=0,command_copy=0,command_list=0;
    reg [63:0] command_source=0,command_destination=0,command_bytes=0;
    reg [63:0] command_rows=0,command_width=0,command_list_bytes=0;
    reg ingress=0,ingress_tag=0,reply=0,reply_tag=0,reply_error=0;
    reg [127:0] ingress_generation=0,reply_generation=0;
    reg [63:0] ingress_offset=0,reply_confirmed=0;
    reg [255:0] ingress_data=0;
    reg wait_start=0,wait_tag=0,wait_timed=0,wait_advance=1;
    reg [63:0] wait_budget=1;
    wire progress=1'b0,progress_tag=1'b0,read_ready=1'b1;
    wire [127:0] progress_generation=128'd0;
    wire [63:0] progress_confirmed=64'd0;
    wire list_read_ready=1'b0,list_ack=1'b0,list_ack_tag=1'b0;
    wire [63:0] list_read_data=64'd0,list_ack_index=64'd0;
    wire [127:0] list_ack_generation=128'd0;

    wire command_ready,command_bad_address,command_stage_conflict;
    wire [63:0] bad_address;
    wire [127:0] command_generation,command_sequence,active_generation;
    wire ingress_accept,reply_accept,quiet;
    wire [1:0] lease_valid,lease_writes,list_leases;
    wire [127:0] lease_bases,lease_sizes,list_bases,list_sizes;
    wire wait_admissible,waiting,wait_error,wait_deadline,publish,active_wait_tag;
    wire service_valid,service_stage;
    wire [63:0] service_base,service_address,service_source,service_extent;
    wire [5:0] service_bytes;
    wire [255:0] service_data;
    wire progress_accept,read_next,offer_valid,offer_tag,offer_copy;
    wire [63:0] read_address,offer_address,offer_offset,offer_source;
    wire [127:0] offer_generation,external_confirmed;
    wire [5:0] read_bytes,offer_bytes,external_commit_bytes;
    wire list_read_next,list_ack_accept,list_offer_valid,list_offer_tag,list_offer_bad;
    wire [127:0] list_offer_generation,external_confirmed_blocks;
    wire [63:0] list_read_address,list_offer_index,list_offer_address;
    wire unused_outputs = &{1'b0,lease_writes,list_bases,list_sizes,progress_accept,
        read_address,read_bytes,offer_address,offer_offset,offer_source,offer_generation,
        list_ack_accept,list_offer_tag,list_offer_bad,list_offer_generation,list_read_address,
        list_offer_index,list_offer_address,external_confirmed_blocks};

    strata_dma_two_tags #(
        .LOCAL_BYTES(LOCAL_BYTES),.ALLOW_OUTBOUND(1),.ALLOW_LIST(1),.STAGE_BYTES(STAGE_BYTES)
    ) dut(.*);

    task automatic tick;
        #5;clk=1;#5;clk=0;#1;
    endtask

    task automatic request(input bit tag,staged,input [63:0] source,destination,bytes);
        command_tag=tag;command_stage=staged;command_source=source;
        command_destination=destination;command_bytes=bytes;command=1;#1;
    endtask

    task automatic accept_request(input [127:0] sequence_number,generation);
        if(!command_ready || command_bad_address || command_stage_conflict || command_sequence!=sequence_number ||
                command_generation!=generation)
            $fatal(1,"tag %b generation %0d allocation rejected",command_tag,generation);
        tick;command=0;#1;
    endtask

    task automatic begin_wait(input bit tag);
        wait_tag=tag;wait_start=1;#1;
        if(!wait_admissible)$fatal(1,"tag %b wait rejected",tag);
        tick;wait_start=0;#1;
        if(!waiting || active_wait_tag!=tag)$fatal(1,"wrong active wait");
    endtask

    task automatic beat(
        input bit tag,input [127:0] generation,input [63:0] offset,input [7:0] pattern
    );
        ingress=1;ingress_tag=tag;ingress_generation=generation;
        ingress_offset=offset;ingress_data={32{pattern}};#1;
        if(!ingress_accept)$fatal(1,"tag %b generation %0d beat rejected",tag,generation);
        tick;ingress=0;#1;
    endtask

    task automatic respond(input bit tag,input [127:0] generation,input bit error_reply);
        reply=1;reply_tag=tag;reply_generation=generation;reply_error=error_reply;#1;
        if(!reply_accept)$fatal(1,"tag %b generation %0d response rejected",tag,generation);
        tick;reply=0;reply_error=0;#1;
    endtask

    task automatic check_slice(input [63:0] address,input [5:0] width,input [7:0] pattern);
        if(!service_valid || service_address!==address || service_bytes!==width ||
                service_data!=={32{pattern}})
            $fatal(1,"wrong publication slice at byte %0d",address);
    endtask

    task automatic check_stage(
        input [63:0] source,base,extent,input [127:0] generation
    );
        if(!service_stage || service_source!==source || service_base!==base ||
                service_extent!==extent || active_generation!==generation)
            $fatal(1,"wrong instruction staging metadata for generation %0d",generation);
    endtask

    initial begin
        tick;reset=0;
        request(0,1,0,64'(STAGE_BYTES),4);
        if(!command_bad_address || bad_address!=64'(STAGE_BYTES))
            $fatal(1,"staging capacity overrun accepted");
        tick;command=0;
        if(!quiet || command_generation!=1)$fatal(1,"rejected allocation changed a slot");
        request(0,0,0,64'(LOCAL_BYTES),4);
        if(!command_bad_address || bad_address!=64'(LOCAL_BYTES))
            $fatal(1,"larger staging SRAM admitted an oversized local request");
        command=0;

        // A staging command never schedules outbound/list reads. Fill its
        // greater-than-local capacity, including the final partial SRAM row.
        command_put=1;command_copy=1;command_list=1;command_list_bytes=8;
        request(0,1,SHARED_SOURCE,0,64'(STAGE_BYTES));
        if(read_next || offer_valid || list_read_next || list_offer_valid)
            $fatal(1,"staging command attempted an outbound/list operation");
        accept_request(1,1);
        command_put=0;command_copy=0;command_list=0;command_list_bytes=0;
        if(quiet || lease_valid!=0 || lease_bases!=0 || lease_sizes!=0 || list_leases!=0 ||
                service_stage || read_next || offer_valid)
            $fatal(1,"staging request leaked into the local lease or service view");

        request(1,1,0,64'(STAGE_BYTES)-4,4);
        if(command_ready || command_bad_address || !command_stage_conflict)
            $fatal(1,"overlapping stage lease accepted or misclassified");
        tick;command=0;
        request(1,0,128,0,32);
        accept_request(2,1);
        if(lease_valid!=2'b10 || lease_sizes!={64'd32,64'd0})
            $fatal(1,"same numerical local address did not get an independent lease");

        begin_wait(0);
        check_stage(SHARED_SOURCE,0,64'(STAGE_BYTES),1);
        if(service_valid || publish)$fatal(1,"waiting stage was visible before completion");
        for(integer offset=0;offset<STAGE_BYTES;offset=offset+32)
            beat(0,1,64'(offset),8'(offset/32+1));
        reply=1;reply_tag=0;reply_generation=1;#1;
        if(!reply_accept)$fatal(1,"staging completion rejected during the wait");
        for(integer offset=0;offset<STAGE_BYTES;offset=offset+32)begin
            check_stage(SHARED_SOURCE,0,64'(STAGE_BYTES),1);
            check_slice(64'(offset),6'(STAGE_BYTES-offset>32 ? 32 : STAGE_BYTES-offset),8'(offset/32+1));
            if(publish!==(offset==STAGE_BYTES-4))$fatal(1,"wrong staging publication edge");
            if(publish)begin
                // Reuse the same staging address and tag on its release edge.
                request(0,1,64'd256,4,4);
                check_stage(SHARED_SOURCE,0,64'(STAGE_BYTES),1);
                accept_request(3,2);
            end else begin
                tick;reply=0;#1;
            end
        end
        if(service_stage || service_source!=0 || service_extent!=0 ||
                lease_valid!=2'b10 || lease_sizes[63:0]!=0)
            $fatal(1,"stage metadata leaked across publication");
        ingress=1;ingress_tag=0;ingress_generation=1;ingress_offset=0;#1;
        if(ingress_accept)$fatal(1,"stale generation reached reused staging tag");
        ingress=0;

        beat(1,1,0,8'h35);respond(1,1,0);
        beat(0,2,0,8'h53);respond(0,2,0);
        begin_wait(0);
        check_stage(256,4,4,2);
        check_slice(4,4,8'h53);
        if(!publish)$fatal(1,"reused tag did not publish");
        tick;
        begin_wait(1);
        if(service_stage || !publish)$fatal(1,"local publication was routed to staging");
        check_slice(0,32,8'h35);
        tick;

        request(0,1,~64'b0,~64'b0,0);
        accept_request(4,3);
        if(command_ready || quiet || lease_valid!=0 || command_stage_conflict)
            $fatal(1,"zero stage tag lifetime or lease status incorrect");
        begin_wait(0);
        check_stage(~64'b0,~64'b0,0,3);
        if(!publish || service_valid)$fatal(1,"empty stage did not publish without service");
        tick;
        if(!quiet || service_stage || lease_valid!=0 || lease_sizes[63:0]!=0)
            $fatal(1,"empty stage remained visible");

        // Local descriptors and payloads also have a separate address space.
        command_list=1;command_rows=1;command_width=16;command_list_bytes=8;
        request(0,0,8,16,16);
        accept_request(5,4);
        command_list=0;command_list_bytes=0;
        if(list_leases!=2'b01)$fatal(1,"local list did not retain its descriptor lease");
        request(1,1,0,8,64);
        accept_request(6,2);
        if(list_leases!=2'b01 || lease_valid!=2'b01)
            $fatal(1,"stage changed local list or payload leases");

        reset=1;tick;reset=0;
        request(0,1,0,4,40);
        accept_request(1,1);
        request(1,1,0,44,4);
        if(!command_ready || command_bad_address)$fatal(1,"adjacent stage leases conflict");
        command=0;command_put=1;
        request(1,0,4,96,24);
        accept_request(2,1);
        command_put=0;
        beat(0,1,0,8'h12);beat(0,1,32,8'h34);respond(0,1,0);
        begin_wait(0);
        check_slice(4,32,8'h12);
        if(offer_valid || publish)$fatal(1,"outbound consumed a reserved service byte");
        tick;
        check_slice(36,8,8'h34);
        if(!offer_valid || offer_tag!=1 || offer_bytes!=24 || offer_copy)
            $fatal(1,"outbound could not use the unreserved service bytes");
        reply_confirmed=24;reply_tag=1;reply_generation=1;reply=1;#1;
        if(!reply_accept || external_commit_bytes!=24 || !publish)
            $fatal(1,"outbound and staging did not share the final service edge");
        tick;reply=0;reply_confirmed=0;#1;
        if(external_confirmed!={64'd24,64'd0})$fatal(1,"outbound progress was incorrect");
        begin_wait(1);
        if(!publish || service_valid || service_stage)$fatal(1,"outbound wait behavior changed");
        tick;

        request(0,1,0,4,64);
        accept_request(3,2);
        beat(0,2,0,8'hfc);begin_wait(0);
        reply=1;reply_tag=0;reply_generation=2;reply_error=1;#1;
        if(!reply_accept || !wait_error || service_valid || publish)
            $fatal(1,"failed staging wait exposed data");
        tick;reply=0;reply_error=0;
        request(1,1,0,32,4);
        if(command_ready || !command_stage_conflict || service_valid || publish || wait_deadline)
            $fatal(1,"failed staging wait released its lease or published");
        command=0;

        reset=1;tick;reset=0;
        wait_timed=1;wait_budget=3;
        request(0,1,256,4,4);
        accept_request(1,1);
        beat(0,1,0,8'hb1);respond(0,1,0);
        begin_wait(0);
        check_slice(4,4,8'hb1);
        if(publish || wait_deadline)$fatal(1,"early staging service changed the deadline");
        tick;
        if(service_valid || publish || wait_deadline)$fatal(1,"staging escaped before its deadline");
        tick;
        check_stage(256,4,4,1);
        if(!publish || service_valid || wait_deadline)$fatal(1,"stage missed its exact deadline");
        tick;

        wait_budget=1;
        request(1,1,0,16,4);
        accept_request(2,1);
        begin_wait(1);
        if(!wait_deadline || service_valid || publish)$fatal(1,"late stage did not miss its deadline");
        tick;
        beat(1,1,0,8'hb2);respond(1,1,0);
        request(0,1,128,16,4);
        if(command_ready || !command_stage_conflict || service_valid || publish)
            $fatal(1,"late response resurrected staging");
        command=0;
        $display("PASS: instruction staging slots, leases, reuse and shared service");
        $finish;
    end
endmodule
