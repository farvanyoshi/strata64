module tb_sc_config #(
    parameter integer LOCAL_BYTES=524288,
    parameter integer ENTRY_BITS=11
);
    reg clk=0,reset=1,advance=1,accept_bundle=1;
    reg configure=0,standalone=1,operand_poison=0;
    reg core_quiet=1,cache_quiet=1,any_dirty=0,any_pinned=0,reserved_range=1;
    reg [63:0] requested_base=0,requested_word=0;
    wire candidate_enabled;
    wire [21:0] candidate_bytes;
    wire [4:0] cause;
    wire accepted_config;
    wire [63:0] active_base;
    wire [3:0] active_line_shift,active_set_shift;
    wire [2:0] active_ways;
    wire active_lru;
    wire [11:0] active_entries;
    wire [21:0] active_bytes;
    strata_sc_config #(.LOCAL_BYTES(LOCAL_BYTES),.ENTRY_BITS(ENTRY_BITS)) dut(.*);

    task automatic edge_check(input [4:0] expected_cause,input bit commit);
        #1;
        if(cause!==expected_cause || accepted_config!==commit)
            $fatal(1,"configuration cause or acceptance differs, got %0d/%b",cause,accepted_config);
        #1;clk=1;#1;clk=0;#1;
    endtask

    task automatic state_check(
        input [63:0] base,input [3:0] line_shift,set_shift,input [2:0] ways,
        input bit lru,input [11:0] entries,input [21:0] bytes
    );
        if({active_base,active_line_shift,active_set_shift,active_ways,active_lru,active_entries,active_bytes}
                !=={base,line_shift,set_shift,ways,lru,entries,bytes})
            $fatal(1,"active configuration differs");
    endtask

    initial begin
        edge_check(0,0);reset=0;
        state_check(0,0,0,0,0,0,0);
        requested_base=256;requested_word=64'he16;
        configure=1;reserved_range=0;
        edge_check(7,0);
        if(!candidate_enabled || candidate_bytes!=384)
            $fatal(1,"ownership adapter did not receive the complete candidate extent");
        reserved_range=1;accept_bundle=0;
        edge_check(0,0);
        accept_bundle=1;advance=0;
        edge_check(0,0);
        state_check(0,0,0,0,0,0,0);
        advance=1;
        edge_check(0,1);
        state_check(256,6,1,3,1,6,384);

        requested_base=0;requested_word=64'h1000;
        operand_poison=1;standalone=0;core_quiet=0;
        edge_check(6,0);
        standalone=1;
        edge_check(7,0);
        core_quiet=1;cache_quiet=0;
        edge_check(7,0);
        cache_quiet=1;any_dirty=1;
        edge_check(7,0);
        any_dirty=0;any_pinned=1;
        edge_check(7,0);
        any_pinned=0;
        edge_check(3,0);
        operand_poison=0;
        edge_check(6,0);
        state_check(256,6,1,3,1,6,384);

        // 2,048 256-byte lines fill the reference local store exactly.
        requested_word=64'h8b8;
        if(LOCAL_BYTES>=524288 && ENTRY_BITS==11)begin
            edge_check(0,1);
            state_check(0,8,11,1,0,2048,524288);
        end else begin
            edge_check(6,0);
            state_check(256,6,1,3,1,6,384);
        end
        requested_word=0;reserved_range=0;
        edge_check(0,1);
        state_check(0,0,0,0,0,0,0);
        if(candidate_enabled || candidate_bytes!=0)$fatal(1,"disabled cache requested ownership");
        $display("PASS: cache configuration acceptance (%0d LS bytes, %0d entries)",LOCAL_BYTES,1<<ENTRY_BITS);
        $finish;
    end
endmodule
