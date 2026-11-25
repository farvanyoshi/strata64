module tb_dma_geometry;
    reg [63:0] source,destination,rows,row_bytes,stride;
    wire [63:0] total,fault_address;
    wire bad_size,bad_address;
    strata_dma_geometry #(.LOCAL_BYTES(128)) dut(.*);

    task automatic expect_shape(input [63:0] src,dst,count,width,step,
        input size_error,address_error,input [63:0] bad);
        begin
            source=src;destination=dst;rows=count;row_bytes=width;stride=step;#1;
            if(bad_size!==size_error || bad_address!==address_error)
                $fatal(1,"bad DMA geometry decision");
            if(address_error && fault_address!==bad)$fatal(1,"wrong bad address");
            if(!size_error && total!==count*width)$fatal(1,"wrong packed size");
        end
    endtask
    initial begin
        expect_shape(104,13,3,8,64'(-32),0,0,0);
        expect_shape(3,0,2,8,64'(-32),0,1,3);
        expect_shape(~64'b0,~64'b0,0,~64'b0,64'h8000000000000000,0,0,0);
        expect_shape(~64'b0,~64'b0,~64'b0,0,64'h8000000000000000,0,0,0);
        expect_shape(0,0,64'd16777217,1,1,1,0,0);
        expect_shape(0,0,64'd4096,64'd4097,1,1,0,0);
        expect_shape(0,0,3,8,64'h7fffffffffffffff,0,1,0);
        expect_shape(64'hfffffffffffffff0,0,2,8,64'd32,0,1,64'hfffffffffffffff0);
        expect_shape((64'd1<<60)+16,0,2,8,64'(-32),0,1,(64'd1<<60)-16);
        expect_shape(0,127,1,2,0,0,1,127);
        expect_shape(0,0,16,8,0,0,0,0);

        for(integer count=0;count<10;count=count+1)
            for(integer width=0;width<10;width=width+1)
                for(integer step=-32;step<=32;step=step+1)begin
                    integer last;
                    last=64+(count-1)*step;
                    if(count==0 || width==0)
                        expect_shape(64,19,64'(count),64'(width),64'(step),0,0,0);
                    else if(last<0)
                        expect_shape(64,19,64'(count),64'(width),64'(step),0,1,64);
                    else
                        expect_shape(64,19,64'(count),64'(width),64'(step),0,
                                     19+count*width>128,19);
                end
        $display("PASS: 6511 packed-DMA geometry cases including signed stride and overflow");
        $finish;
    end
endmodule
