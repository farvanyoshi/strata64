module tb_dma_service_split;
    reg valid;
    reg [63:0] address;
    reg [5:0] count;
    reg [255:0] data;
    wire [511:0] write_address,write_data;
    wire [63:0] write_mask;
    strata_dma_service_split dut(.*);

    reg [7:0] observed[0:127];
    reg [127:0] touched;
    integer next_byte;
    initial begin
        valid=1;
        for(integer n=0;n<32;n=n+1)data[n*8 +:8]=8'(3*n+7);
        for(integer start=32;start<64;start=start+1)begin
            for(integer width=0;width<=32;width=width+1)begin
                address=64'(start);count=6'(width);touched=0;
                for(integer n=0;n<128;n=n+1)observed[n]=8'hf1;
                #1;
                for(integer port=0;port<8;port=port+1)begin
                    for(integer lane=0;lane<8;lane=lane+1)begin
                        if(write_mask[port*8+lane])begin
                            next_byte=int'(write_address[port*64 +:64])+lane;
                            if(next_byte<start || next_byte>=start+width ||
                               ((next_byte>>3)&3)!=(port%4) || touched[next_byte])
                                $fatal(1,"overlapping, out-of-range or wrong-bank fragment");
                            touched[next_byte]=1;
                            observed[next_byte]=write_data[port*64+lane*8 +:8];
                        end
                    end
                end
                for(integer n=0;n<128;n=n+1)
                    if(observed[n]!==((n>=start && n<start+width) ? 8'(3*(n-start)+7) : 8'hf1))
                        $fatal(1,"incorrect service payload, tail or canary");
            end
        end
        valid=0;#1;
        if(write_mask!==0)$fatal(1,"inactive service wrote bytes");
        $display("PASS: 1056 inbound DMA slice alignment/length combinations");
        $finish;
    end
endmodule
