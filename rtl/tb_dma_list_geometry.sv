module tb_dma_list_geometry;
    localparam integer LOCAL_BYTES=128;
    localparam [63:0] SHARED=64'd1<<60,DRAM_END=64'd1073741824,SHARED_END=SHARED+64'd33554432;
    reg [63:0] list_base,count,payload_base,payload_bytes,address,block_bytes;
    reg payload_write;
    wire [63:0] list_bytes,bad_address;
    wire bad,conflict,valid;
    strata_dma_list_geometry #(.LOCAL_BYTES(LOCAL_BYTES)) ranges(.*);
    strata_dma_list_target entry(.*);

    task automatic check_range(input [63:0] list_at,rows,payload_at,size,expected_address,
        input bit writes,expected_bad,expected_overlap);
        begin
            list_base=list_at;count=rows;payload_base=payload_at;payload_bytes=size;payload_write=writes;
            #1;
            if(bad!==expected_bad || conflict!==expected_overlap ||
               (bad && bad_address!==expected_address))
                $fatal(1,"bad list geometry: list %0d rows %0d payload %0d size %0d",
                    list_at,rows,payload_at,size);
        end
    endtask
    task automatic check_entry(input [63:0] start,width,input bit expected);
        begin
            address=start;block_bytes=width;#1;
            if(valid!==expected)$fatal(1,"entry %h width %0d",start,width);
        end
    endtask

    integer cases=0;
    initial begin
        for(integer list_at=0;list_at<=128;list_at=list_at+7)
            for(integer rows=1;rows<=16;rows=rows+1)
                for(integer payload_at=0;payload_at<=128;payload_at=payload_at+11)
                    for(integer size=1;size<=23;size=size+11)begin
                        reg list_ok,payload_ok,overlap;
                        list_ok=list_at+8*rows<=LOCAL_BYTES;
                        payload_ok=payload_at+size<=LOCAL_BYTES;
                        overlap=payload_at<list_at+8*rows && list_at<payload_at+size;
                        check_range(64'(list_at),64'(rows),64'(payload_at),64'(size),
                            payload_ok ? 64'(list_at) : 64'(payload_at),1,
                            !list_ok || !payload_ok,list_ok && payload_ok && overlap);
                        if(list_bytes!=64'(8*rows))$fatal(1,"wrong list extent");
                        cases=cases+1;
                    end
        check_range(21,2,30,9,0,0,0,0);
        check_range(64'hfffffffffffffffc,1,0,8,64'hfffffffffffffffc,1,1,0);
        check_range(0,64'd1<<61,0,1,0,1,1,0);
        check_range('1,'1,'1,0,0,1,0,0);
        if(list_bytes!=0)$fatal(1,"empty DMA reserved descriptor bytes");
        check_entry(DRAM_END-11,11,1);
        check_entry(DRAM_END-10,11,0);
        check_entry(SHARED_END-11,11,1);
        check_entry(SHARED_END-10,11,0);
        check_entry(64'd2<<60,8,0);
        check_entry(DRAM_END-1,'1,0);
        $display("PASS: %0d DMA list ranges with widened bounds and ordered aperture checks",cases+10);
        $finish;
    end
endmodule
