module tb_dma_list_cursor;
    reg clk=0,reset=1,start=0,accept_entry=0,invalid_entry=0;
    reg [63:0] list_base=11,rows=0,block_bytes=0;
    reg [5:0] committed_bytes=0;
    wire [63:0] block,block_offset,entry_address,next_entry_address,width;
    wire entry_pending,next_entry_pending,invalid_prefix,gather_done;
    wire [5:0] chunk_bytes,next_chunk_bytes;
    strata_dma_list_cursor dut(.*);

    task tick;begin #1;clk=1;#1;clk=0;#1;end endtask
    task automatic begin_list(input integer count,size);
        begin
            rows=64'(count);block_bytes=64'(size);start=1;tick();start=0;
            if(block!=0 || block_offset!=0 || invalid_prefix || width!=block_bytes)
                $fatal(1,"old list state retained after allocation");
        end
    endtask

    integer checks=0;
    initial begin
        tick();reset=0;
        for(integer size=1;size<=97;size=size+1)
            for(integer count=0;count<=5;count=count+1)begin
                integer cursor;
                begin_list(count,size);
                cursor=0;
                while(cursor<size*count)begin
                    integer length,after_cursor,tail;
                    length=size-cursor%size;
                    if(length>32)length=32;
                    if(!entry_pending || chunk_bytes!=6'(length) ||
                       block!=64'(cursor/size) || block_offset!=64'(cursor%size) ||
                       entry_address!=list_base+64'(8*(cursor/size)))
                        $fatal(1,"incorrect scatter boundary: width %0d cursor %0d",size,cursor);
                    committed_bytes=6'(length);#1;
                    after_cursor=cursor+length;
                    tail=after_cursor==size*count ? 0 : size-after_cursor%size;
                    if(tail>32)tail=32;
                    if(next_chunk_bytes!=6'(tail) || next_entry_pending!=(tail!=0) ||
                       next_entry_address!=list_base+64'(8*(after_cursor/size)))
                        $fatal(1,"incorrect scatter lookahead");
                    tick();
                    committed_bytes=0;#1;
                    cursor=after_cursor;
                    checks=checks+1;
                end
                if(entry_pending || block!=64'(count) || block_offset!=0)$fatal(1,"incorrect completed block count");
            end
        begin_list(3,35);
        accept_entry=1;tick();accept_entry=0;
        tick();
        if(block!=1 || invalid_prefix)$fatal(1,"gather did not wait for acknowledgment");
        accept_entry=1;invalid_entry=1;#1;
        if(!invalid_prefix || !next_entry_pending)$fatal(1,"bad target not associated with its acceptance");
        tick();
        invalid_entry=0;#1;
        if(!invalid_prefix || next_entry_pending || !gather_done)
            $fatal(1,"terminal gather acknowledgment incorrect");
        tick();accept_entry=0;
        begin_list(64,0);
        if(entry_pending || next_entry_pending || chunk_bytes!=0)$fatal(1,"zero work offered a descriptor");
        $display("PASS: %0d independently checked DMA scatter boundaries and gather acknowledgments",checks);
        $finish;
    end
endmodule
