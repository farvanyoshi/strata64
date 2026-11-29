module tb_ifetch_geometry;
    localparam [31:0] CODE_WORDS=32768;
    localparam [63:0] CODE_BYTES=131072;
    localparam [63:0] DRAM_BYTES=1073741824;
    localparam [63:0] SHARED_BASE=64'h1000_0000_0000_0000;
    localparam [63:0] SHARED_BYTES=33554432;
    localparam [63:0] REMOTE_BASE=64'h2000_0000_0000_0000;
    localparam [63:0] REMOTE_BYTES=524288;
    localparam [63:0] DMA_LIMIT=16777216;

    reg [63:0] source,destination,bytes;
    reg [31:0] occupied_end_words;
    wire bad_size,bad_address,occupied;
    wire [63:0] fault_address;
    integer cases=0;

    strata_ifetch_geometry dut(
        .source(source),.destination(destination),.bytes(bytes),
        .occupied_end_words(occupied_end_words),.bad_size(bad_size),
        .bad_address(bad_address),.occupied(occupied),.fault_address(fault_address)
    );

    // Use subtraction from the available length instead of widened end sums.
    function automatic bit contains(
        input [63:0] start,length,base,capacity
    );
        return start>=base && start<base+capacity && length<=capacity-(start-base);
    endfunction

    task automatic check(
        input [63:0] source_case,destination_case,length,
        input [31:0] used_words
    );
        bit allowed_source,known_source;
        reg [2:0] expected;
        reg [63:0] expected_address;
        source=source_case;
        destination=destination_case;
        bytes=length;
        occupied_end_words=used_words;

        allowed_source=contains(source_case,length,0,DRAM_BYTES) ||
            contains(source_case,length,SHARED_BASE,SHARED_BYTES);
        known_source=allowed_source;
        for (integer core=0;core<2;core=core+1)
            for (integer owner=0;owner<4;owner=owner+1)
                known_source=known_source || contains(source_case,length,
                    REMOTE_BASE+(64'(core)<<48)+(64'(owner)<<46),REMOTE_BYTES);

        expected=3'b000;
        expected_address=0;
        if (length>DMA_LIMIT) begin
            expected=3'b100;
        end else if (length!=0) begin
            if (!known_source) begin
                expected=3'b010;
                expected_address=source_case;
            end else if (!allowed_source || destination_case%4!=0 || length%4!=0 ||
                    !contains(destination_case,length,0,CODE_BYTES)) begin
                expected=3'b010;
                expected_address=destination_case;
            end else if (destination_case/4<64'(used_words)) begin
                expected=3'b001;
                expected_address=destination_case;
            end
        end

        #1;
        if ({bad_size,bad_address,occupied}!==expected || fault_address!==expected_address)
            $fatal(1,
                "source %h destination %h bytes %h occupied words %h: expected %b at %h, got %b at %h",
                source_case,destination_case,length,used_words,expected,expected_address,
                {bad_size,bad_address,occupied},fault_address);
        cases=cases+1;
    endtask

    reg [63:0] sources[0:17];
    reg [63:0] destinations[0:13];
    reg [31:0] prefix_words[0:6];
    initial begin
        sources[0]=0;
        sources[1]=1;
        sources[2]=DRAM_BYTES-32;
        sources[3]=DRAM_BYTES-4;
        sources[4]=DRAM_BYTES-1;
        sources[5]=DRAM_BYTES;
        sources[6]=SHARED_BASE-1;
        sources[7]=SHARED_BASE;
        sources[8]=SHARED_BASE+SHARED_BYTES-4;
        sources[9]=SHARED_BASE+SHARED_BYTES;
        sources[10]=REMOTE_BASE;
        sources[11]=REMOTE_BASE+REMOTE_BYTES-4;
        sources[12]=REMOTE_BASE+REMOTE_BYTES;
        sources[13]=REMOTE_BASE+64'h0001_c000_0000_0000;
        sources[14]=REMOTE_BASE+64'h0002_0000_0000_0000;
        sources[15]=REMOTE_BASE+64'h0000_0001_0000_0000;
        sources[16]=64'h3000_0000_0000_0000;
        sources[17]=64'hffff_ffff_ffff_ffff;

        destinations[0]=0;
        destinations[1]=1;
        destinations[2]=2;
        destinations[3]=3;
        destinations[4]=4;
        destinations[5]=16;
        destinations[6]=20;
        destinations[7]=CODE_BYTES-32;
        destinations[8]=CODE_BYTES-4;
        destinations[9]=CODE_BYTES-1;
        destinations[10]=CODE_BYTES;
        destinations[11]=CODE_BYTES+4;
        destinations[12]=64'hffff_ffff_ffff_fffc;
        destinations[13]=64'hffff_ffff_ffff_ffff;

        prefix_words[0]=0;
        prefix_words[1]=1;
        prefix_words[2]=5;
        prefix_words[3]=CODE_WORDS-1;
        prefix_words[4]=CODE_WORDS;
        prefix_words[5]=CODE_WORDS+1;
        prefix_words[6]=32'hffff_ffff;

        for (integer s=0;s<18;s=s+1)
            for (integer d=0;d<14;d=d+1)
                for (integer b=0;b<36;b=b+1)
                    for (integer p=0;p<7;p=p+1)
                        check(sources[s],destinations[d],64'(b),prefix_words[p]);

        check(1,0,CODE_BYTES,0);
        check(0,0,CODE_BYTES+4,0);
        check(DRAM_BYTES-DMA_LIMIT,0,DMA_LIMIT,0);
        check(DRAM_BYTES-DMA_LIMIT+1,0,DMA_LIMIT,0);
        check(SHARED_BASE+SHARED_BYTES-DMA_LIMIT,0,DMA_LIMIT,0);
        check(64'hffff_ffff_ffff_ffff,1,DMA_LIMIT+1,CODE_WORDS);
        check(64'hffff_ffff_ffff_ffff,64'hffff_ffff_ffff_ffff,
            64'hffff_ffff_ffff_ffff,CODE_WORDS);
        $display("Checked %0d instruction staging geometry cases",cases);
        $finish;
    end
endmodule
