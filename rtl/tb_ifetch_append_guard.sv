module tb_ifetch_append_guard #(parameter integer CODE_WORDS=64);
    reg clk=0,reset=1,eligible=0;
    reg [127:0] current_epoch=7,expected_epoch=7,new_epoch=8;
    reg [63:0] current_cycle=31,expected_cycle=31;
    reg [31:0] current_entry=0,current_limit=CODE_WORDS-4,expected_limit=CODE_WORDS-4;
    reg [31:0] new_entry=CODE_WORDS-2,new_limit=CODE_WORDS;
    reg begin_append=0,commit_append=0,cancel_append=0;
    reg code_write=0,target_write=0;
    reg [31:0] code_address=0,target_address=0;
    wire begin_accepted,commit_accepted,code_accepted,target_accepted,pending;
    wire [127:0] commit_epoch;
    wire [31:0] commit_entry,commit_limit;
    strata_ifetch_append_guard #(.CODE_WORDS(CODE_WORDS)) dut(.*);

    task automatic tick;
        begin #2;clk=1;#2;clk=0;end
    endtask
    task automatic begin_probe(input reg accepted);
        begin
            begin_append=1;#1;
            if(begin_accepted!==accepted)$fatal(1,"unexpected begin result");
            tick();begin_append=0;
        end
    endtask
    task automatic commit_probe(input reg accepted);
        begin
            commit_append=1;#1;
            if(commit_accepted!==accepted)$fatal(1,"unexpected commit result");
            tick();commit_append=0;
        end
    endtask

    integer word;
    initial begin
        tick();reset=0;
        begin_probe(0);
        eligible=1;expected_epoch=6;begin_probe(0);
        expected_epoch=7;expected_cycle=30;begin_probe(0);
        expected_cycle=31;expected_limit=CODE_WORDS-5;begin_probe(0);
        expected_limit=CODE_WORDS-4;new_epoch=9;begin_probe(0);
        new_epoch=8;new_entry=CODE_WORDS;begin_probe(0);
        new_entry=CODE_WORDS-2;new_limit=CODE_WORDS+1;begin_probe(0);
        new_limit=CODE_WORDS;begin_probe(1);
        if(!pending || commit_entry!=new_entry || commit_limit!=new_limit || commit_epoch!=new_epoch)
            $fatal(1,"captured append metadata differs");
        commit_probe(0);
        if(!pending)$fatal(1,"incomplete commit discarded upload progress");
        code_write=1;code_address=current_limit-1;target_write=1;target_address=1;#1;
        if(code_accepted || target_accepted)$fatal(1,"append allowed a prefix write or a bitmap hole");
        tick();code_write=0;target_write=0;

        // A revoked stop boundary must discard the partial transaction.
        current_cycle=32;commit_probe(0);
        if(pending)$fatal(1,"transaction survived stale stop");
        expected_cycle=current_cycle;begin_probe(1);
        cancel_append=1;commit_probe(0);cancel_append=0;
        if(pending)$fatal(1,"cancelled transaction survived");

        begin_probe(1);
        code_write=1;
        for(word=CODE_WORDS-4;word<CODE_WORDS;word=word+1)begin
            code_address=32'(word);#1;
            if(!code_accepted)$fatal(1,"consecutive inactive word rejected");
            tick();
        end
        code_write=0;
        commit_probe(0);
        target_write=1;
        for(word=0;word<CODE_WORDS/32;word=word+1)begin
            target_address=32'(word);#1;
            if(!target_accepted)$fatal(1,"consecutive map word rejected");
            tick();
        end
        commit_probe(0);
        target_write=0;
        // External header changes cannot replace the captured grant.
        new_epoch=100;new_entry=0;new_limit=0;
        if(commit_epoch!=128'd8 || commit_entry!=CODE_WORDS-2 || commit_limit!=CODE_WORDS)
            $fatal(1,"append grant changed during upload");
        commit_probe(1);
        if(pending)$fatal(1,"accepted append remained live");
        commit_probe(0);
        $display("PASS: verified append guard (%0d instruction words)",CODE_WORDS);
        $finish;
    end
endmodule
