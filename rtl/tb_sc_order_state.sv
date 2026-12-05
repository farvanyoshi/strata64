module tb_sc_order_state #(parameter integer SET_BITS=3);
    localparam integer SETS=1<<SET_BITS;
    localparam [9:0] DEFAULT_ORDER=10'h0e4;
    reg clk=0,reset=1,clear=0;
    reg [2*SET_BITS-1:0] query_sets=0;
    wire [15:0] query_ranks;
    wire [3:0] query_heads;
    reg [2:0] retire=0;
    reg [3*SET_BITS-1:0] retire_sets=0;
    wire [23:0] retire_next_ranks,retire_old_ranks;
    wire [5:0] retire_next_heads,retire_old_heads;
    reg [23:0] supplied_ranks=0;
    reg [5:0] supplied_heads=0;
    reg feedback=0;
    reg [9:0] expected[0:SETS-1];
    integer checked=0;

    strata_sc_order_state #(.SET_BITS(SET_BITS)) dut(.*);

    // Exercise a read-modify-write client connected directly to the old
    // ports. A bypass on those ports would feed its output back to itself.
    for(genvar port=0;port<3;port=port+1)begin:client
        wire [7:0] ranks=retire_old_ranks[port*8 +:8];
        assign retire_next_ranks[port*8 +:8]=feedback ? {ranks[5:0],ranks[7:6]} : supplied_ranks[port*8 +:8];
        assign retire_next_heads[port*2 +:2]=feedback ? retire_old_heads[port*2 +:2]+2'd1 :
            supplied_heads[port*2 +:2];
    end

    task automatic tick;
        #1;clk=1;#1;clk=0;#1;
    endtask

    task automatic initial_order;
        for(integer index=0;index<SETS;index=index+1)expected[index]=DEFAULT_ORDER;
    endtask

    task automatic check_cycle;
        reg [SET_BITS-1:0] index;
        reg [9:0] next_value[0:2];
        reg [9:0] want,prior_order;
        #1;
        for(integer writer=0;writer<3;writer=writer+1)begin
            index=retire_sets[writer*SET_BITS +:SET_BITS];
            prior_order=expected[index];
            if({retire_old_heads[writer*2 +:2],retire_old_ranks[writer*8 +:8]}!==prior_order)
                $fatal(1,"retirement port %0d did not read stored order for set %0d",writer,index);
            if(feedback)begin
                next_value[writer][9:8]=2'((int'(prior_order[9:8])+1)%4);
                for(integer way=0;way<4;way=way+1)
                    next_value[writer][way*2 +:2]=prior_order[((way+3)%4)*2 +:2];
            end else
                next_value[writer]={supplied_heads[writer*2 +:2],supplied_ranks[writer*8 +:8]};
        end
        for(integer reader=0;reader<2;reader=reader+1)begin
            index=query_sets[reader*SET_BITS +:SET_BITS];
            want=expected[index];
            for(integer writer=0;writer<3;writer=writer+1)
                if(retire[writer] && retire_sets[writer*SET_BITS +:SET_BITS]==index)
                    want=next_value[writer];
            if({query_heads[reader*2 +:2],query_ranks[reader*8 +:8]}!==want)
                $fatal(1,"query port %0d saw wrong boundary order for set %0d",reader,index);
        end
        tick;
        if(reset || clear)initial_order;
        else
            for(integer writer=0;writer<3;writer=writer+1)
                if(retire[writer])expected[retire_sets[writer*SET_BITS +:SET_BITS]]=next_value[writer];
        checked=checked+1;
    endtask

    initial begin
        tick;initial_order;reset=0;
        query_sets={SET_BITS'(SETS-1),SET_BITS'(1)};
        retire_sets={SET_BITS'(SETS-1),SET_BITS'(SETS/2),SET_BITS'(0)};
        check_cycle;
        supplied_ranks=24'h4e_39_93;
        supplied_heads={2'd3,2'd2,2'd1};
        retire=3'b111;
        query_sets={SET_BITS'(SETS/2),SET_BITS'(0)};
        check_cycle;
        // The consuming fill's same-boundary data is visible as well.
        supplied_ranks=24'h39_93_4e;
        supplied_heads={2'd0,2'd1,2'd2};
        query_sets={SET_BITS'(1),SET_BITS'(SETS-1)};
        check_cycle;
        feedback=1;
        for(integer index=0;index<32;index=index+1)begin
            retire=3'(index);
            query_sets={retire_sets[(index%3)*SET_BITS +:SET_BITS],SET_BITS'(1)};
            check_cycle;
        end

        // Visit all addresses, including the highest index and wrap from it
        // to set zero. Read each resulting entry after all writes settle.
        for(integer index=0;index<SETS;index=index+1)begin
            retire=3'b111;
            retire_sets={SET_BITS'(index+2),SET_BITS'(index+1),SET_BITS'(index)};
            query_sets={SET_BITS'(index+1),SET_BITS'(index)};
            check_cycle;
        end
        retire=0;
        for(integer index=0;index<SETS;index=index+1)begin
            query_sets={SET_BITS'(index+1),SET_BITS'(index)};
            retire_sets={SET_BITS'(index+2),SET_BITS'(index+1),SET_BITS'(index)};
            check_cycle;
        end

        clear=1;
        retire=3'b111;
        check_cycle;
        clear=0;retire=0;
        for(integer index=0;index<SETS;index=index+1)begin
            query_sets={SET_BITS'(index+1),SET_BITS'(index)};
            check_cycle;
        end
        retire=3'b111;
        check_cycle;
        reset=1;
        check_cycle;
        reset=0;retire=0;
        check_cycle;
        $display("PASS: software-cache order state (%0d sets, %0d boundaries)",SETS,checked);
        $finish;
    end
endmodule
