    reg [63:0] append_stage_base=0,append_stage_size=0;
    generate if(V1_IFETCH_ACTIVATE)begin:append_readback
        always @(posedge clk)begin
            if(reset || activate_committed)begin
                append_stage_base<=0;append_stage_size<=0;
            end else if(ifetch_publish)begin
                append_stage_base<=ifetch_base;append_stage_size<=ifetch_size;
            end
        end
    end endgenerate

    // Drive the exact append and full bitmap authorized by the Rust fixture.
    task automatic checked_append;
        integer upload,index;
        reg [127:0] old_epoch;
        reg [63:0] old_cycle;
        begin
            tick; // Deassert running after the old image halts.
            old_epoch=execution_epoch;old_cycle=cycle;
            if($test$plusargs("checked_append_io"))begin
                upload=HOST_INPUT;
                activate_read=1;activate_read_address=0;tick;
                if(activate_read_valid)$fatal(1,"staged readback exposed resident code");
                for(index=int'(append_stage_base>>2);index<int'((append_stage_base+append_stage_size)>>2);index=index+1)begin
                    activate_read_address=32'(index);tick;
                    if(!activate_read_valid)$fatal(1,"stopped staged readback refused");
                    $display("APPEND_READBACK %0d %08h",index*4,activate_read_data);
                end
                activate_read=0;
                $display("APPEND_READY %0d %0d %0d",old_epoch,old_cycle,program_words);
                $fflush();
            end else upload=$fopen("build/core.append.hex","r");
            if(upload==0)$fatal(1,"missing verified append");
            if($fscanf(upload,"%h %h %h %h %h %h",activate_expected_epoch,activate_epoch,
                       activate_expected_cycle,activate_expected_limit,activate_entry,activate_limit)!=6)
                $fatal(1,"incomplete append header");
            if(activate_expected_epoch!=old_epoch || activate_expected_cycle!=old_cycle ||
               activate_expected_limit!=program_words)
                $fatal(1,"append expected a different stopped boundary");

            activate_begin=1;#1;
            if(activate_begun)$fatal(1,"append began without pristine local memory attestation");
            tick;activate_begin=0;
            activate_pristine_local=1;
            activate_expected_epoch=old_epoch^128'd1;activate_begin=1;#1;
            if(activate_begun)$fatal(1,"stale epoch began append");
            tick;activate_begin=0;activate_expected_epoch=old_epoch;

            activate_begin=1;#1;
            if($test$plusargs("append_retained_call"))begin
                if(activate_begun)$fatal(1,"append began after a native call");
                tick;activate_begin=0;
                $display("APPEND_CONTINUATIONS_HELD");
            end else begin
                if(!activate_begun)$fatal(1,"verified append was refused");
                tick;activate_begin=0;
                activate_commit=1;#1;
                if(activate_committed || !activate_pending)$fatal(1,"incomplete append committed");
                tick;activate_commit=0;

                code_address=0;code_data=0;code_write=1;#1;
                if(activate_code_accepted)$fatal(1,"append exposed a resident code write");
                tick;code_write=0;
                for(index=int'(activate_expected_limit);index<int'(activate_limit);index=index+1)begin
                    if($fscanf(upload,"%h",code_data)!=1)$fatal(1,"incomplete verified code suffix");
                    code_address=CA'(index);code_write=1;#1;
                    if(!activate_code_accepted)$fatal(1,"append code word %0d rejected",index);
                    tick;
                end
                code_write=0;
                activate_commit=1;#1;
                if(activate_committed)$fatal(1,"append committed with the old return map");
                tick;activate_commit=0;
                for(index=0;index<CODE_WORDS/32;index=index+1)begin
                    if($fscanf(upload,"%h",target_data)!=1)$fatal(1,"incomplete verified return map");
                    target_address=CA'(index);target_write=1;#1;
                    if(!activate_target_accepted)$fatal(1,"append return word %0d rejected",index);
                    tick;
                end
                target_write=0;
                if(cycle!=old_cycle || execution_epoch!=old_epoch || !halted ||
                   running || dut.code_limit!=activate_expected_limit)
                    $fatal(1,"upload changed the active installation before commit");
                activate_commit=1;#1;
                if(!activate_committed)$fatal(1,"complete append did not commit");
                tick;activate_commit=0;
                if(execution_epoch!=activate_epoch || pc!=activate_entry || cycle!=1 ||
                   dut.code_limit!=activate_limit || !running || halted || activate_pending)
                    $fatal(1,"append did not start on its verified entry and epoch");
                program_words=activate_limit;
                $display("APPEND_ACTIVATED %0d %0d %0d",execution_epoch,pc,cycle);
                $fflush();
            end
            if(upload!=HOST_INPUT)$fclose(upload);
            activate_pristine_local=0;
        end
    endtask
