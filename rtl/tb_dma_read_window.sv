module tb_dma_read_window;
    localparam integer LOCAL_BYTES=128;
    reg clk=0,reset=1,read=0;
    reg [6:0] address;
    reg [5:0] count;
    wire [1:0] low_row,high_row;
    wire [7:0] read_words;
    reg [511:0] word_data;
    wire ready;
    wire [255:0] data;
    strata_dma_read_window #(.LOCAL_BYTES(LOCAL_BYTES)) dut(.*);
    function automatic [7:0] at(input integer offset);
        at=8'(11+offset*53);
    endfunction
    for(genvar word_index=0;word_index<8;word_index=word_index+1)begin:words
        wire [1:0] row=word_index<4 ? low_row : high_row;
        always @(posedge clk)
            for(integer n=0;n<8;n=n+1)
                word_data[64*word_index+8*n +:8]<=read_words[word_index] ?
                    at(32*int'(row)+8*(word_index%4)+n) : 8'hxx;
    end
    task tick;begin #2;clk=1;#2;clk=0;end endtask
    integer cases;
    initial begin
        tick();
        reset=0;
        cases=0;
        for(integer start=0;start<LOCAL_BYTES;start=start+1)
            for(integer n=0;n<=32 && start+n<=LOCAL_BYTES;n=n+1)begin
                read=1;address=7'(start);count=6'(n);#1;
                for(integer word_index=0;word_index<8;word_index=word_index+1)begin
                    integer begin_byte;
                    begin_byte=32*(start/32)+8*word_index;
                    if(read_words[word_index] !== (n!=0 && begin_byte<start+n && start<begin_byte+8))
                        $fatal(1,"word enable at address %0d count %0d word %0d",start,n,word_index);
                end
                tick();
                if(ready !== (n!=0))$fatal(1,"unexpected synchronous validity");
                for(integer index=0;index<32;index=index+1)
                    if(data[8*index +:8] !== (index<n ? at(start+index) : 8'b0))
                        $fatal(1,"returned byte at address %0d count %0d offset %0d",start,n,index);
                cases=cases+1;
            end
        read=0;tick();
        if(ready || data!=0)$fatal(1,"idle window retained a beat");
        $display("PASS: %0d outbound DMA read windows",cases);
        $finish;
    end
endmodule
