module tb_strata_ieee64;
    reg clk=0,enable=0;
    reg [1:0] op;
    reg [63:0] a,b,c,expected;
    reg [63:0] pending [0:1];
    reg [1:0] valid=0;
    wire [63:0] result;
    integer input_file,rc,issued=0,checked=0,drain;
    strata_ieee_pipeline dut(.clk(clk),.enable(enable),.opcode(op),
        .input_a(a),.input_b(b),.input_c(c),.result(result));
    task tick;
        begin
            #5;clk=1;#5;
            if(valid[0])begin
                if(result !== pending[0])
                    $fatal(1,"case %0d: actual %016h, expected %016h",checked,result,pending[0]);
                checked=checked+1;
            end
            valid={enable,valid[1]};
            pending[0]=pending[1];pending[1]=expected;
            clk=0;
        end
    endtask
    initial begin
        input_file=$fopen("vectors.hex","r");
        if(input_file==0)$fatal(1,"missing independent oracle");
        while(!$feof(input_file))begin
            rc=$fscanf(input_file,"%h %h %h %h %h\n",op,a,b,c,expected);
            if(rc==5)begin enable=1;tick;issued=issued+1;end
            else if(!$feof(input_file))$fatal(1,"malformed oracle");
        end
        enable=0;
        for(drain=0;drain<2;drain=drain+1)tick;
        if(issued!=checked)$fatal(1,"missing result");
        $display("CHECKED %0d",checked);
        $finish;
    end
endmodule
