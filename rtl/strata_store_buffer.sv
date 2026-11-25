// One ordered 16-entry store epoch for a fetched context. The single write
// service drains in issue order. The core blocks architectural local-data
// observation until the last service boundary retires.
module strata_store_buffer #(parameter integer WORD_ADDRESS_BITS=16)(
    input wire clk,reset,
    input wire [1:0] append,
    input wire [2*WORD_ADDRESS_BITS-1:0] append_address,
    input wire [127:0] append_data,
    input wire commit,discard,
    output reg [4:0] count,
    output wire busy,publishing,
    output wire [16*WORD_ADDRESS_BITS-1:0] entry_addresses,
    output wire [1023:0] entry_data,
    output wire write_enable,
    output wire [WORD_ADDRESS_BITS-1:0] write_address,
    output wire [63:0] write_data
);
    reg [WORD_ADDRESS_BITS-1:0] addresses [0:15];
    reg [63:0] data [0:15];
    reg [3:0] remaining;
    assign busy=remaining!=0;
    assign publishing=remaining==1;
    // The first entry can use the commit issue edge. The last possible
    // entry drains at issue+16, including for a full epoch.
    wire [3:0] drain_index=busy ? 4'd0-remaining : 4'd0;
    assign write_enable=!reset && (commit || busy) && {1'b0,drain_index}<count;
    assign write_address=addresses[drain_index];
    assign write_data=data[drain_index];
    for(genvar entry=0;entry<16;entry=entry+1)begin:export_entries
        assign entry_addresses[entry*WORD_ADDRESS_BITS +:WORD_ADDRESS_BITS]=addresses[entry];
        assign entry_data[entry*64 +:64]=data[entry];
    end

    wire [3:0] first=count[3:0];
    wire [3:0] second=first+{3'b0,append[0]};
    always @(posedge clk)begin
        if(reset)begin
            count<=0;
            remaining<=0;
        end else if(busy)begin
            remaining<=remaining-1;
            if(publishing)count<=0;
        end else if(commit)remaining<=15;
        else if(discard)count<=0;
        else if(|append)begin
            if(append[0])begin
                addresses[first]<=append_address[0 +:WORD_ADDRESS_BITS];
                data[first]<=append_data[63:0];
            end
            if(append[1])begin
                addresses[second]<=append_address[WORD_ADDRESS_BITS +:WORD_ADDRESS_BITS];
                data[second]<=append_data[127:64];
            end
            count<=count+{4'b0,append[0]}+{4'b0,append[1]};
        end
    end
endmodule
