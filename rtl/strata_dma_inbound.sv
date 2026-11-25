// One inbound DMA allocation with a shadow payload. Each service edge hands
// at most 32 bytes to the local publication path. The receiver must keep those
// bytes private until publish. A failed transfer retains its write lease.
module strata_dma_inbound #(
    parameter integer LOCAL_BYTES=524288,
    parameter bit CHECK_SOURCE=1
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
    output wire allocated,pending,lease_valid,
    output reg [63:0] lease_base,lease_bytes,
    input wire wait_start,
    input wire wait_timed,wait_advance,
    input wire [63:0] wait_budget,
    output reg waiting,
    output wire wait_error,wait_deadline,publish,
    output wire service_valid,
    output wire [63:0] service_address,
    output wire [5:0] service_bytes,
    output wire [255:0] service_data
);
    localparam integer ROWS=LOCAL_BYTES/32;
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

    wire [64:0] local_end={1'b0,command_destination}+{1'b0,command_bytes};
    wire [64:0] global_end={5'b0,command_source[59:0]}+{1'b0,command_bytes};
    wire local_in_range=local_end<=65'(LOCAL_BYTES);
    wire global_in_range=!CHECK_SOURCE || (command_source[63:60]==0 && global_end<=DRAM_BYTES) ||
        (command_source[63:60]==1 && global_end<=SHARED_BYTES);
    assign command_bad_address=command_bytes!=0 && (!local_in_range || !global_in_range);
    assign bad_address=!global_in_range ? command_source : command_destination;
    assign command_ready=(state==FREE || publish) && !(&generation);
    assign command_generation=generation+128'd1;
    assign active_generation=generation;
    assign allocated=state!=FREE;
    assign pending=state==PENDING;
    assign lease_valid=allocated && !publish && lease_bytes!=0;

    wire [63:0] input_left=lease_bytes-received;
    wire [63:0] input_bytes=input_left>64'd32 ? 64'd32 : input_left;
    assign ingress_accept=ingress && state==PENDING && ingress_generation==generation &&
        ingress_offset==received && input_left!=0;
    wire input_complete=received==lease_bytes ||
        (ingress_accept && input_left<=64'd32);
    assign reply_accept=reply && state==PENDING && reply_generation==generation &&
        (reply_error || input_complete);

    wire success=state==READY || (reply_accept && !reply_error);
    wire [63:0] output_left=lease_bytes-served;
    wire wait_due=waiting && !wait_failed && (!timed || deadline_remaining==0);
    assign wait_error=wait_due && (state==ERROR || (reply_accept && reply_error));
    assign service_valid=waiting && !wait_failed && success && output_left!=0;
    assign service_address=lease_base+served;
    assign service_bytes=service_valid ? (output_left>32 ? 6'd32 : output_left[5:0]) : 6'b0;
    wire [63:0] next_served=served+64'(service_bytes);
    // A final ingress packet and response can tie with the initial service.
    assign service_data=service_valid && ingress_accept && ingress_offset==served ?
        ingress_data : next_payload;
    assign publish=wait_due && success && output_left<=64'd32;
    assign wait_deadline=wait_due && timed && !publish && !wait_error;

    always @(posedge clk)begin
        if(reset)begin
            state<=FREE;generation<=0;lease_base<=0;lease_bytes<=0;
            waiting<=0;received<=0;served<=0;next_payload<=0;
            timed<=0;wait_failed<=0;deadline_remaining<=0;
        end else begin
            if(ingress_accept)begin
                payload[ROW_WIDTH'(received>>5)]<=ingress_data;
                received<=received+input_bytes;
                if(received==0)next_payload<=ingress_data;
            end
            if(reply_accept)state<=reply_error ? ERROR : READY;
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
                lease_base<=command_destination;lease_bytes<=command_bytes;
                received<=0;served<=0;
            end
        end
    end
endmodule
