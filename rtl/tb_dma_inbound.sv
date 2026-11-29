module tb_dma_inbound #(parameter integer LOCAL_BYTES=128);
    reg clk=0,reset=1,command=0,ingress=0,reply=0,reply_error=0,wait_start=0;
    reg wait_timed=0,wait_advance=1;
    reg [63:0] wait_budget=1;
    reg [63:0] command_source=0,command_destination=0,command_bytes=0,ingress_offset=0;
    reg [127:0] ingress_generation=0,reply_generation=0;
    reg [255:0] ingress_data=0;
    wire command_ready,command_bad_address,ingress_accept,reply_accept;
    wire allocated,pending,lease_valid,waiting,wait_error,wait_deadline,publish,service_valid;
    wire [127:0] command_generation,active_generation;
    wire [63:0] bad_address,lease_base,lease_bytes,service_address;
    wire [5:0] service_bytes;
    wire [255:0] service_data;
    wire command_stage=1'b0;
    wire stage_lease_valid,staging;
    wire [63:0] stage_source;
    wire command_put=1'b0,command_copy=1'b0,progress=1'b0,beat_available=1'b0;
    wire progress_accept,lease_write,external_only;
    wire [63:0] progress_confirmed=64'b0,reply_confirmed=64'b0;
    wire [63:0] external_base,external_offset,next_external_offset;
    wire [5:0] publication_budget=6'd32;
    wire [5:0] outbound_limit=6'd32;
    wire outbound_bad_target=1'b0;
    wire [5:0] external_commit_bytes,prior_service_bytes;
    strata_dma_inbound #(.LOCAL_BYTES(LOCAL_BYTES)) dut(.*);
    task tick;begin #5;clk=1;#5;clk=0;#1;end endtask

    task automatic beat(input [63:0] offset,input [7:0] bits);
        begin
            ingress=1;ingress_generation=1;ingress_offset=offset;ingress_data={32{bits}};
            #1;if(!ingress_accept)$fatal(1,"staging beat rejected");
            tick;ingress=0;#1;
        end
    endtask
    task automatic check_service(input [63:0] address,input [5:0] bytes,input [7:0] bits);
        if(!service_valid || service_address!==address || service_bytes!==bytes || service_data!=={32{bits}})
            $fatal(1,"incorrect service slice");
    endtask

    initial begin
        tick;reset=0;
        command_destination=64'hffffffffffffffff;command_bytes=2;
        #1;if(!command_bad_address || bad_address!=command_destination)$fatal(1,"wrapping local end accepted");
        command_destination=13;command_source=(64'd1<<60)+64'd33554431;
        #1;if(!command_bad_address || bad_address!=command_source)$fatal(1,"out-of-bounds global source accepted");
        command_source=64'd1<<60;command_bytes=65;command=1;
        #1;if(!command_ready || command_bad_address || command_generation!=1)$fatal(1,"valid allocation rejected");
        tick;command=0;#1;
        if(command_ready || !pending || !lease_valid || lease_base!=13 || lease_bytes!=65 ||
           active_generation!=1)$fatal(1,"lease missing after allocation");

        ingress=1;ingress_offset=32;ingress_generation=1;
        #1;if(ingress_accept)$fatal(1,"out-of-order ingress accepted");
        ingress_offset=0;ingress_generation=2;
        #1;if(ingress_accept)$fatal(1,"stale generation accepted");
        ingress=0;
        beat(0,8'h12);beat(32,8'h34);
        reply=1;reply_generation=1;
        #1;if(reply_accept || service_valid || publish)$fatal(1,"incomplete ingress published");
        reply=0;wait_start=1;tick;wait_start=0;
        if(!waiting || publish)$fatal(1,"waiting state not retained");

        // Arrival of the partial final beat ties with the response.
        ingress=1;ingress_generation=1;ingress_offset=64;ingress_data={32{8'h56}};
        reply=1;#1;
        if(!ingress_accept || !reply_accept || publish)$fatal(1,"completion/service tie broken");
        check_service(13,32,8'h12);
        tick;ingress=0;reply=0;
        check_service(45,32,8'h34);
        if(!lease_valid || publish)$fatal(1,"lease released before final slice");
        tick;
        check_service(77,1,8'h56);
        if(!publish || lease_valid || !command_ready || command_generation!=2)
            $fatal(1,"tail did not publish and release at its boundary");

        // A new zero-byte request can take the released allocation on the
        // same edge and may use otherwise invalid addresses.
        command=1;command_bytes=0;command_destination=~64'b0;command_source=~64'b0;
        #1;if(command_bad_address)$fatal(1,"zero length consulted addresses");
        tick;command=0;wait_start=1;#1;
        if(lease_valid || publish || service_valid || !allocated)$fatal(1,"zero transfer reservation wrong");
        tick;wait_start=0;
        if(!publish || service_valid)$fatal(1,"zero transfer requires one wait cycle and no service");
        tick;

        command=1;command_destination=0;command_source=0;command_bytes=8;
        tick;command=0;wait_start=1;reply_generation=3;reply=1;reply_error=1;#1;
        if(!reply_accept || wait_error)$fatal(1,"terminal error boundary incorrect");
        tick;wait_start=0;reply=0;#1;
        if(!wait_error || wait_deadline || !lease_valid || command_ready || publish || service_valid)
            $fatal(1,"failed inbound request lost its lease or became visible");

        reset=1;tick;reset=0;
        command=1;command_destination=0;command_source=0;command_bytes=64'(LOCAL_BYTES);
        tick;command=0;
        for(integer offset=0;offset<LOCAL_BYTES;offset=offset+32)
            beat(64'(offset),8'(offset/32));
        reply=1;reply_error=0;reply_generation=1;wait_start=1;
        tick;reply=0;wait_start=0;#1;
        for(integer offset=0;offset<LOCAL_BYTES;offset=offset+32)begin
            check_service(64'(offset),32,8'(offset/32));
            if(publish!==(offset==LOCAL_BYTES-32))$fatal(1,"wrong maximum-transfer boundary");
            tick;
        end
        if(stage_lease_valid || staging || stage_source!=0)
            $fatal(1,"local allocation acquired instruction staging state");
        if(!lease_write || progress_accept || external_only || external_base!=0 || external_offset!=0 ||
                next_external_offset!=0 || external_commit_bytes!=0 || prior_service_bytes!=0)
            $fatal(1,"inbound-only profile enabled outbound service");
        $display("PASS: inbound DMA shadow staging, generation, range, service and retained failure");
        $finish;
    end
endmodule
