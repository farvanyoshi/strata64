module tb_dma_write_progress;
    reg beat_available,progress,reply,reply_error;
    reg [63:0] extent,offset,confirmed,reply_confirmed;
    reg [5:0] chunk_limit;
    wire progress_accept,reply_accept;
    wire [5:0] beat_bytes,committed_bytes;
    strata_dma_write_progress dut(.*);
    integer cases=0;
    initial begin
        for(integer size=0;size<=97;size=size+1)
            for(integer cursor=0;cursor<=size;cursor=cursor+32)begin
                extent=64'(size);offset=64'(cursor);
                for(integer limit=1;limit<=32;limit=limit+7)
                for(integer mask=0;mask<16;mask=mask+1)
                    for(integer wrong=0;wrong<4;wrong=wrong+1)begin
                        integer count,moved,after_step;
                        reg step_ok,response_ok;
                        chunk_limit=6'(limit);
                        {beat_available,progress,reply,reply_error}=4'(mask);
                        count=0;
                        for(integer byte_n=cursor;byte_n<size && byte_n<cursor+limit;byte_n=byte_n+1)
                            count=count+1;
                        confirmed=64'(cursor+count+(wrong&1));
                        step_ok=beat_available && progress && count>0 && (wrong&1)==0;
                        after_step=cursor+(step_ok ? count : 0);
                        reply_confirmed=64'(after_step+(wrong>>1));
                        response_ok=reply && (reply_error ? wrong<2 :
                            cursor==size || (beat_available && cursor+count==size));
                        moved=step_ok || (response_ok && !reply_error && cursor<size) ? count : 0;
                        #1;
                        if({progress_accept,reply_accept,beat_bytes,committed_bytes} !==
                           {step_ok,response_ok,6'(count),6'(moved)})
                            $fatal(1,"size %0d cursor %0d inputs %0d/%0d",size,cursor,mask,wrong);
                        cases=cases+1;
                    end
            end
        $display("PASS: %0d outbound DMA progress boundaries",cases);
        $finish;
    end
endmodule
