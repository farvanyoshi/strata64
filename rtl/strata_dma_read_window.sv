// Read one packed DMA beat from two adjacent rows of four 64-bit banks.
// Each read enable covers only a word intersecting the requested byte range.
module strata_dma_read_window #(
    parameter integer LOCAL_BYTES=524288,
    localparam integer ROW_BITS=$clog2(LOCAL_BYTES/32)
) (
    input wire clk,reset,
    input wire read,
    input wire [$clog2(LOCAL_BYTES)-1:0] address,
    input wire [5:0] count,
    output wire [ROW_BITS-1:0] low_row,high_row,
    output wire [7:0] read_words,
    input wire [511:0] word_data,
    output reg ready,
    output wire [255:0] data
);
    assign low_row=address[$clog2(LOCAL_BYTES)-1:5];
    assign high_row=low_row+1'b1;
    wire [5:0] start_byte={1'b0,address[4:0]};
    wire [6:0] end_byte={1'b0,start_byte}+{1'b0,count};
    reg [4:0] captured_offset;
    reg [5:0] captured_count;
    wire [255:0] packed_data=word_data[{1'b0,captured_offset,3'b0} +:256];
    for(genvar word_index=0;word_index<8;word_index=word_index+1)begin:word_select
        assign read_words[word_index]=read && (count!=0) &&
            {1'b0,start_byte}<7'(8*(word_index+1)) && 7'(8*word_index)<end_byte;
    end
    for(genvar index=0;index<32;index=index+1)begin:byte_select
        assign data[8*index +:8]=(ready && captured_count>6'(index)) ?
            packed_data[8*index +:8] : 8'b0;
    end
    always @(posedge clk)begin
        if(reset)begin
            ready<=0;
            captured_offset<=0;
            captured_count<=0;
        end else begin
            ready<=read && count!=0;
            if(read)begin
                captured_offset<=address[4:0];
                captured_count<=count;
            end
        end
    end
endmodule
