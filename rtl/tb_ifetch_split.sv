module tb_ifetch_split;
    localparam integer CODE_WORDS=64,ROW_BITS=$clog2(CODE_WORDS/16);
    reg valid;
    reg [63:0] address;
    reg [5:0] count;
    reg [255:0] data;
    wire [15:0] write_valid;
    wire [16*ROW_BITS-1:0] write_row;
    wire [511:0] write_word;
    strata_ifetch_split #(.CODE_WORDS(CODE_WORDS)) dut(.*);

    integer cases=0;
    initial begin
        for(integer i=0;i<8;i=i+1)data[i*32 +:32]=32'h5ea7c01d^32'(i*12329);
        valid=1;
        for(integer first=0;first<=CODE_WORDS;first=first+1)
            for(integer words=0;words<=8;words=words+1)begin
                address=64'(first*4);count=6'(words*4);#1;
                if(first+words>CODE_WORDS)begin
                    if(write_valid!=0)$fatal(1,"write beyond code capacity");
                end else begin
                    if($countones(write_valid)!=words)$fatal(1,"wrong word count");
                    for(integer bank=0;bank<16;bank=bank+1)
                        if(write_valid[bank])begin
                            integer location,offset;
                            location=int'(write_row[bank*ROW_BITS +:ROW_BITS])*16+bank;
                            offset=location-first;
                            if(offset<0 || offset>=words ||
                               write_word[bank*32 +:32]!==data[32*offset +:32])
                                $fatal(1,"incorrect mapping at word %0d + %0d",first,offset);
                        end
                end
                cases=cases+1;
            end
        address=64'hfffffffffffffffc;count=8;#1;
        if(write_valid!=0)$fatal(1,"wrapping slice accepted");
        address=1;#1;
        if(write_valid!=0)$fatal(1,"unaligned address accepted");
        address=0;count=6;#1;
        if(write_valid!=0)$fatal(1,"partial syllable accepted");
        count=36;#1;
        if(write_valid!=0)$fatal(1,"oversize slice accepted");
        valid=0;count=4;#1;
        if(write_valid!=0)$fatal(1,"idle slice wrote a word");
        $display("PASS: %0d instruction DMA slice mappings and malformed beats",cases+5);
        $finish;
    end
endmodule
