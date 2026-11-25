module tb_strata_approximation;
    reg clk=0,enable=0;
    reg [1:0] op;
    reg [31:0] operand,expected;
    reg [31:0] pending [0:3];
    reg [3:0] valid=0,exponential=0;
    wire [31:0] reciprocal_result,exp2_result;
    wire [31:0] result=exponential[0] ? exp2_result : reciprocal_result;
    integer input_file,rc,issued=0,checked=0,drain,i;
    strata_f32_reciprocal reciprocal(.clk(clk),.enable(enable && op!=2),
        .square_root(op==1),.operand(operand),.result(reciprocal_result));
    strata_f32_exp2 exp2(.clk(clk),.enable(enable && op==2),.operand(operand),.result(exp2_result));
    task tick;
        begin
            #5;clk=1;#5;
            if(valid[0])begin
                if(result !== pending[0])
                    $fatal(1,"case %0d: actual %08h, expected %08h",checked,result,pending[0]);
                checked=checked+1;
            end
            valid={enable,valid[3:1]};
            exponential={op==2,exponential[3:1]};
            for(i=0;i<3;i=i+1)pending[i]=pending[i+1];
            pending[3]=expected;
            clk=0;
        end
    endtask
    initial begin
        input_file=$fopen("vectors.hex","r");
        if(input_file==0)$fatal(1,"missing independent oracle");
        while(!$feof(input_file))begin
            rc=$fscanf(input_file,"%h %h %h\n",op,operand,expected);
            if(rc==3)begin enable=1;tick;issued=issued+1;end
            else if(!$feof(input_file))$fatal(1,"malformed oracle");
        end
        enable=0;
        for(drain=0;drain<4;drain=drain+1)tick;
        if(issued!=checked)$fatal(1,"missing result");
        $display("CHECKED %0d",checked);
        $finish;
    end
endmodule
