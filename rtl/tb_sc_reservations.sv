module tb_sc_reservations #(
    parameter integer SET_BITS=3
);
    localparam integer SETS=1 << SET_BITS;
    reg clk=0,reset=1,advance=1,accept_bundle=0;
    reg [1:0] active=0,lookup=0,dma=0,all_sets=0,consume=0;
    reg [2*SET_BITS-1:0] issue_sets=0;
    reg [1:0] issue_tags=0;
    wire [1:0] conflict;
    wire quiet;
    strata_sc_reservations #(.SET_BITS(SET_BITS)) dut(.*);

    // The oracle stores an absolute expiration per set and a half-open set
    // range per live request. It uses no fixed pipeline entries.
    integer cycle=0,checked=0;
    integer reserved_until[0:SETS-1];
    integer lease_first[0:1],lease_end[0:1];
    reg [31:0] random_state=32'hb02de897;

    task automatic clock_edge;
        begin #2;clk=1;#2;clk=0;end
    endtask

    task automatic check_boundary;
        integer first[0:1],limit[0:1];
        integer lane,other,set_id,tag;
        reg expected_quiet;
        reg [1:0] expected_conflict,live;
        begin
            expected_conflict=0;
            expected_quiet=1;
            for(tag=0;tag<2;tag=tag+1)begin
                live[tag]=lease_end[tag]>lease_first[tag] && !(advance && consume[tag]);
                if(live[tag])expected_quiet=0;
            end
            for(set_id=0;set_id<SETS;set_id=set_id+1)
                if(reserved_until[set_id]>cycle)expected_quiet=0;

            for(lane=0;lane<2;lane=lane+1)begin
                first[lane]=all_sets[lane] ? 0 : int'(issue_sets[lane*SET_BITS +:SET_BITS]);
                limit[lane]=all_sets[lane] ? SETS : first[lane]+1;
            end
            for(lane=0;lane<2;lane=lane+1)begin
                if(active[lane])begin
                    other=1-lane;
                    if(active[other] && first[lane]<limit[other] && first[other]<limit[lane])
                        expected_conflict[lane]=1;
                    if(active[other] && dma[lane] && dma[other] && issue_tags[lane]==issue_tags[other])
                        expected_conflict[lane]=1;
                    for(set_id=first[lane];set_id<limit[lane];set_id=set_id+1)
                        if(reserved_until[set_id]>cycle)expected_conflict[lane]=1;
                    for(tag=0;tag<2;tag=tag+1)
                        if(live[tag] && ((first[lane]<lease_end[tag] && lease_first[tag]<limit[lane]) ||
                                        (dma[lane] && issue_tags[lane]==1'(tag))))
                            expected_conflict[lane]=1;
                end
            end
            #1;
            if(conflict!==expected_conflict || quiet!==expected_quiet)
                $fatal(1,"cycle %0d active %b conflict %b expected %b quiet %b expected %b",
                    cycle,active,conflict,expected_conflict,quiet,expected_quiet);
            checked=checked+1;
            if(advance)begin
                for(tag=0;tag<2;tag=tag+1)
                    if(consume[tag])lease_end[tag]=lease_first[tag];
                if(accept_bundle && expected_conflict==0)begin
                    for(lane=0;lane<2;lane=lane+1)begin
                        if(active[lane] && lookup[lane])reserved_until[first[lane]]=cycle+4;
                        if(active[lane] && dma[lane])begin
                            tag=int'(issue_tags[lane]);
                            lease_first[tag]=first[lane];lease_end[tag]=limit[lane];
                        end
                    end
                end
                cycle=cycle+1;
            end
            clock_edge();
        end
    endtask

    integer index;
    initial begin
        for(index=0;index<SETS;index=index+1)reserved_until[index]=0;
        for(index=0;index<2;index=index+1)begin lease_first[index]=0;lease_end[index]=0;end
        clock_edge();reset=0;
        active=3;lookup=3;issue_sets={SET_BITS'(SETS-1),SET_BITS'(0)};accept_bundle=1;
        check_boundary();
        issue_sets={SET_BITS'(1),SET_BITS'(0)};
        check_boundary();
        advance=0;
        repeat(4)check_boundary();
        advance=1;
        repeat(3)check_boundary();
        active=0;repeat(4)check_boundary();
        // Consume tag 0 and reuse it on the same boundary, then reserve
        // the complete cache. Host time cannot age or consume reservations.
        active=1;lookup=0;dma=1;issue_tags=0;check_boundary();
        repeat(16)check_boundary();
        consume=1;advance=0;check_boundary();
        advance=1;check_boundary();
        all_sets=1;check_boundary();
        consume=0;active=2;dma=0;all_sets=0;check_boundary();
        consume=1;check_boundary();

        repeat(1600)begin
            random_state=32'd1664525*random_state+32'd1013904223;
            active=random_state[1:0];
            dma=random_state[3:2];
            all_sets=random_state[5:4] & random_state[9:8];
            lookup=random_state[7:6] & ~dma & ~all_sets;
            consume=random_state[11:10] & random_state[17:16];
            advance=|random_state[13:12];
            accept_bundle=|random_state[15:14];
            issue_tags=random_state[31:30];
            issue_sets={random_state[16 +:SET_BITS],random_state[0 +:SET_BITS]};
            check_boundary();
        end
        $display("PASS: cache reservations %0d checked boundaries, %0d sets",checked,SETS);
        $finish;
    end
endmodule
