module tb_scalar_core #(parameter integer CODE_WORDS=1024,parameter integer LOCAL_BYTES=1024,parameter integer TRAP_REGISTER=3,parameter [63:0] TRAP_VALUE=0);
    localparam integer CA=$clog2(CODE_WORDS),LA=$clog2(LOCAL_BYTES/8);
    reg trap_resume=0,trap_register_write=0;
    wire trap_ready;wire [31:0] fault_pc;wire [63:0] fault_cycle;wire [2:0] fault_cause;
    reg clk=0,reset=1,start=0,code_write=0,local_write=0;
    reg [31:0] program_words=0,code_data=0;
    reg [CA-1:0] code_address=0;
    reg [LA-1:0] local_address=0,debug_local_address=0;
    reg [63:0] local_data=0;
    reg [5:0] debug_register=0;
    wire running,halted,fault,issue_valid,pipeline_busy;
    wire [31:0] pc;
    wire [63:0] cycle,debug_value,debug_local_value;
    integer fd,rc,n,i,expect_fault,done,inject_write,inject_start,repair,repair_mode;
    reg [31:0] word;
    strata_scalar_core #(.CODE_WORDS(CODE_WORDS),.LOCAL_BYTES(LOCAL_BYTES)) dut(
        .trap_resume(trap_resume),.trap_register_write(trap_register_write),.trap_register(6'(TRAP_REGISTER)),.trap_value(TRAP_VALUE),
        .trap_ready(trap_ready),.fault_pc(fault_pc),.fault_cycle(fault_cycle),.fault_cause(fault_cause),
        .clk(clk),.reset(reset),.start(start),.program_words(program_words),
        .code_write(code_write),.code_address(code_address),.code_data(code_data),
        .local_write(local_write),.local_address(local_address),.local_data(local_data),
        .running(running),.halted(halted),.fault(fault),.pc(pc),.cycle(cycle),.issue_valid(issue_valid),.pipeline_busy(pipeline_busy),
        .debug_register(debug_register),.debug_value(debug_value),.debug_local_address(debug_local_address),.debug_local_value(debug_local_value)
    );
    task tick;begin #5;clk=1;#5;clk=0;end endtask
    initial begin
        expect_fault=$test$plusargs("fault");repair=$test$plusargs("repair");repair_mode=repair;
        inject_write=$test$plusargs("write_while_running");
        inject_start=$test$plusargs("start_while_running");
        tick;reset=0;
        fd=$fopen("build/core.hex","r");if(fd==0)$fatal(1,"missing image");
        n=0;
        while(!$feof(fd))begin
            rc=$fscanf(fd,"%h\n",word);
            if(rc==1)begin code_write=1;code_address=CA'(n);code_data=word;tick;n=n+1;end
        end
        $fclose(fd);code_write=0;program_words=32'(n);
        for(i=0;i<128;i=i+1)begin local_write=1;local_address=LA'(i);local_data=0;tick;end
        local_write=0;start=1;tick;start=0;
        done=0;
        for(i=0;i<100000 && !done;i=i+1)begin
            #1;
            if(issue_valid)$display("ISSUE %0d %0d",cycle,pc);
            // Host attempts during execution must not modify either SRAM.
            if(inject_write)begin code_write=1;code_address=0;code_data=0;local_write=1;local_address=0;local_data=64'hffffffffffffffff;end
            if(inject_start && i==2)start=1;
            tick;start=0;
            if(trap_ready && repair)begin
                $display("TRAP %0d %0d %0d",fault_pc,fault_cycle,cycle);
                $display("CAUSE %0d",fault_cause);
                code_write=1;code_address=CA'(fault_pc);code_data=0;
                trap_register_write=1;trap_resume=1;tick;code_write=0;trap_register_write=0;trap_resume=0;repair=0;
            end
            if(fault && !expect_fault)$fatal(1,"unexpected fault at %0d",pc);
            if(halted || (fault && !pipeline_busy))done=1;
        end
        code_write=0;local_write=0;
        if(!done)$fatal(1,"timeout");
        if(expect_fault && !fault && !repair_mode)$fatal(1,"expected fault");
        $display("FAULT %0d",fault);
        if(fault)$display("FAULT_CONTEXT %0d %0d %0d %0d",fault_pc,fault_cycle,cycle,fault_cause);
        $display("CYCLES %0d",cycle);
        for(i=0;i<64;i=i+1)begin debug_register=6'(i);#1;$display("REG %0d %0d",i,debug_value);end
        for(i=0;i<128;i=i+1)begin debug_local_address=LA'(i);#1;$display("MEM %0d %0d",i,debug_local_value);end
        $finish;
    end
endmodule
