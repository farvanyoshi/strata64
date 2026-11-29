module tb_ifetch_load_guard #(parameter integer CODE_WORDS=64);
    localparam integer TARGET_WORDS=CODE_WORDS/32;
    localparam [127:0] FIRST_EPOCH=128'd1<<64;

    reg clk=0,reset=1,running=0,fault=0,start=0,code_write=0,target_write=0;
    reg [31:0] code_address=0,target_address=0,program_words=4;
    reg [127:0] install_epoch=FIRST_EPOCH,execution_epoch=0;
    wire accepted_start,accepted_code_write,accepted_target_write;
    strata_ifetch_load_guard #(.CODE_WORDS(CODE_WORDS)) dut(.*);

    task automatic cycle(
        input bit request_start,request_code,request_target,
        input [31:0] code_index,target_index,input [2:0] expected
    );
        start=request_start;code_write=request_code;target_write=request_target;
        code_address=code_index;target_address=target_index;
        #1;
        if({accepted_start,accepted_code_write,accepted_target_write}!==expected)
            $fatal(1,
                "start/code/target expected %b got %b (code %h, target %h, image length %0d)",
                expected,{accepted_start,accepted_code_write,accepted_target_write},
                code_index,target_index,program_words);
        #1;clk=1;#1;clk=0;#1;
    endtask

    initial begin
        cycle(1,1,1,0,0,3'b000);
        reset=0;
        cycle(1,1,1,0,0,3'b000);
        running=1;
        cycle(0,1,1,0,0,3'b000);
        running=0;fault=1;
        cycle(0,1,1,0,0,3'b000);
        fault=0;

        cycle(0,1,1,1,32'h8000_0000,3'b000);
        cycle(0,1,1,0,32'h8000_0000,3'b010);
        cycle(0,1,0,0,0,3'b000);
        cycle(1,1,1,1,0,3'b000);
        cycle(0,1,0,1,0,3'b010);
        cycle(0,1,0,3,0,3'b000);
        cycle(0,1,0,2,0,3'b010);
        cycle(0,1,0,3,0,3'b010);
        // Complete code is insufficient without every bitmap word.
        cycle(1,0,0,0,0,3'b000);
        for(integer index=0;index<TARGET_WORDS;index=index+1)
            cycle(0,0,1,0,32'(index),3'b001);
        cycle(0,0,1,0,32'(TARGET_WORDS),3'b000);

        program_words=0;
        cycle(1,0,0,0,0,3'b000);
        program_words=3;
        cycle(1,0,0,0,0,3'b000);
        program_words=5;
        cycle(1,0,0,0,0,3'b000);
        program_words=4;install_epoch=0;
        cycle(1,0,0,0,0,3'b000);
        install_epoch=FIRST_EPOCH;
        running=1;
        cycle(1,1,1,4,0,3'b000);
        running=0;fault=1;
        cycle(1,1,1,4,0,3'b000);
        fault=0;
        cycle(1,1,1,4,0,3'b100);

        execution_epoch=FIRST_EPOCH;install_epoch=FIRST_EPOCH+128'd1;
        program_words=5;
        cycle(1,1,1,0,0,3'b000);
        // Recovery from a partial upload needs to start both streams at zero.
        cycle(0,1,1,0,0,3'b011);
        reset=1;
        cycle(0,1,1,1,1,3'b000);
        reset=0;
        cycle(0,1,1,1,1,3'b000);
        for(integer index=0;index<CODE_WORDS;index=index+1)
            cycle(0,1,index<TARGET_WORDS,32'(index),32'(index),
                index<TARGET_WORDS ? 3'b011 : 3'b010);
        cycle(0,1,1,32'(CODE_WORDS),32'(TARGET_WORDS),3'b000);

        program_words=32'(CODE_WORDS)+32'd1;
        cycle(1,0,0,0,0,3'b000);
        program_words=32'(CODE_WORDS);
        install_epoch=FIRST_EPOCH-128'd1;
        cycle(1,0,0,0,0,3'b000);
        install_epoch=FIRST_EPOCH;
        cycle(1,0,0,0,0,3'b000);
        install_epoch=FIRST_EPOCH+128'd1;
        cycle(1,0,0,0,0,3'b100);

        execution_epoch=install_epoch;install_epoch=install_epoch+128'd1;
        cycle(1,0,0,0,0,3'b000);
        $display("PASS: ifetch boot upload guard (%0d instruction words)",CODE_WORDS);
        $finish;
    end
endmodule
