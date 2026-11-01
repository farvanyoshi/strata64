module tb_i1;
    reg clk=0,reset=1;
    reg [383:0] bundle_words;
    reg [3:0] bundle_length;
    wire ready,halted,fault;
    wire [31:0] pc;
    wire [63:0] cycle,debug_value;
    reg [5:0] debug_register=0;
    reg [31:0] image[0:4095];
    integer i,k,d,fd,rc,syllables;
    strata_i1 dut(clk,reset,1'b1,bundle_words,bundle_length,ready,pc,cycle,halted,fault,debug_register,debug_value);
    always @* begin
        bundle_words=0;bundle_length=0;
        for(k=0;k<12;k=k+1)begin
            if(bundle_length==0)begin
                bundle_words[k*32 +:32]=image[pc+k];
                if(image[pc+k][31])bundle_length=k+1;
            end
        end
    end
    initial begin
        fd=$fopen("build/rtl.hex","r");if(fd==0)$fatal(1,"missing image");
        syllables=0;
        while(!$feof(fd))begin rc=$fscanf(fd,"%h\n",image[syllables]);if(rc==1)syllables=syllables+1;end
        $fclose(fd);
        #5;clk=1;#5;clk=0;reset=0;
        for(i=0;i<100000;i=i+1)begin
            #5;
            if(ready)$display("ISSUE %0d %0d",cycle,pc);
            clk=1;#5;clk=0;
            if(fault)$fatal(1,"RTL decode fault at %0d",pc);
            if(halted)begin
                $display("CYCLES %0d",cycle);
                for(d=0;d<64;d=d+1)begin debug_register=d;#1;$display("REG %0d %0d",d,debug_value);end
                $finish;
            end
        end
        $fatal(1,"timeout");
    end
endmodule
