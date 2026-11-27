module tb_dma_copy_geometry;
    localparam [63:0] SHARED=64'd1<<60,DRAM_END=64'd1073741824,
        SHARED_END=SHARED+64'd33554432,LIMIT=64'd16777216;
    reg [63:0] source,destination,bytes;
    wire bad_size,bad_address,snapshot;
    wire [63:0] fault_address;
    strata_dma_copy_geometry dut(.*);
    reg [63:0] anchors[0:13];
    function automatic bit byte_valid(input [64:0] address);
        byte_valid=address<65'(DRAM_END) || (address>=65'(SHARED) && address<65'(SHARED_END));
    endfunction
    integer cases=0;
    initial begin
        anchors[0]=0;anchors[1]=3;anchors[2]=4;anchors[3]=7;anchors[4]=15;
        anchors[5]=DRAM_END-13;anchors[6]=DRAM_END-1;anchors[7]=DRAM_END;
        anchors[8]=SHARED;anchors[9]=SHARED+4;anchors[10]=SHARED_END-13;
        anchors[11]=SHARED_END;anchors[12]=64'd2<<60;anchors[13]='1;
        for(integer src=0;src<14;src=src+1)
            for(integer dst=0;dst<14;dst=dst+1)
                for(integer n=0;n<=34;n=n+1)begin
                    bit source_valid,destination_valid,overlap;
                    source=anchors[src];destination=anchors[dst];bytes=64'(n);
                    source_valid=1;destination_valid=1;overlap=0;
                    for(integer i=0;i<n;i=i+1)begin
                        source_valid=source_valid && byte_valid({1'b0,source}+65'(i));
                        destination_valid=destination_valid && byte_valid({1'b0,destination}+65'(i));
                        for(integer j=0;j<n;j=j+1)
                            overlap=overlap || {1'b0,source}+65'(i)=={1'b0,destination}+65'(j);
                    end
                    #1;
                    if(bad_size || bad_address!==(!source_valid || !destination_valid) ||
                       (bad_address && fault_address!==(!source_valid ? source : destination)) ||
                       snapshot!==(source_valid && destination_valid && overlap))
                        $fatal(1,"copy from %h to %h size %0d",source,destination,n);
                    cases=cases+1;
                end
        source=SHARED;destination=DRAM_END-LIMIT;bytes=LIMIT;#1;
        if(bad_size || bad_address || snapshot)$fatal(1,"exact maximum rejected");
        bytes=LIMIT+1;#1;
        if(!bad_size || bad_address || snapshot)$fatal(1,"maximum overflow accepted");
        $display("PASS: %0d global DMA copy intervals and overlap checks",cases+2);
        $finish;
    end
endmodule
