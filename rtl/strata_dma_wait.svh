`ifndef STRATA_DMA_WAIT_SVH
`define STRATA_DMA_WAIT_SVH
// Common consuming wait for a DMA tag. ready includes service granted on
// this boundary. error includes eligible terminal responses at this edge.
module strata_dma_wait (
    input wire clk,reset,start,timed_mode,advance,
    input wire [63:0] budget,
    input wire ready,error,
    output reg waiting,
    output wire live,publish,wait_error,deadline
);
    reg timed,failed;
    reg [63:0] remaining;
    assign live=waiting && !failed;
    wire due=live && (!timed || remaining==0);
    assign wait_error=due && error;
    assign publish=due && ready;
    assign deadline=due && timed && !publish && !wait_error;

    always @(posedge clk)begin
        if(reset)begin
            waiting<=0;timed<=0;failed<=0;remaining<=0;
        end else begin
            if(start && !waiting)begin
                waiting<=1;timed<=timed_mode;
                failed<=0;remaining<=timed_mode ? budget-64'd1 : 64'b0;
            end else if(waiting && timed && advance && remaining!=0)remaining<=remaining-64'd1;
            if(wait_error || deadline)failed<=1;
            if(publish)waiting<=0;
        end
    end
endmodule
`endif
