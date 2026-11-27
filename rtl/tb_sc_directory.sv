module tb_sc_directory #(
    parameter integer ENTRY_BITS=11
);
    localparam integer ENTRIES=1 << ENTRY_BITS;
    reg clk=0,reset=1,clear=0,fill=0;
    reg [1:0] query=3,ways_minus_one=0;
    reg [2*ENTRY_BITS-1:0] query_first=0;
    wire [511:0] query_backing;
    wire [23:0] query_flags;
    reg [ENTRY_BITS-1:0] scan_entry=0;
    wire [63:0] scan_backing;
    wire [2:0] scan_flags;
    wire any_pinned,any_dirty;
    reg [ENTRY_BITS-1:0] fill_entry=0;
    reg [63:0] fill_backing=0;
    reg [1:0] retire=0,issue=0;
    reg [2*ENTRY_BITS-1:0] retire_entries=0,issue_entries=0;
    reg [5:0] retire_flags=0,issue_flags=0;
    strata_sc_directory #(.ENTRY_BITS(ENTRY_BITS)) dut(.*);

    reg [2:0] flags[0:ENTRIES-1];
    integer checked=0;
    function automatic [63:0] tag_for(input integer entry);
        tag_for=64'h1000_0000_0000_0000+64'(entry)*64'd128;
    endfunction
    task automatic clock_edge;
        begin #2;clk=1;#2;clk=0;end
    endtask
    task automatic check_queries;
        integer port,way,first,entry;
        reg [2:0] expected_flags;
        reg [63:0] expected_backing;
        begin
            #1;
            for(port=0;port<2;port=port+1)begin
                first=int'(query_first[port*ENTRY_BITS +:ENTRY_BITS]);
                for(way=0;way<4;way=way+1)begin
                    entry=first+way;
                    expected_flags=0;expected_backing=0;
                    if(query[port] && way<=int'(ways_minus_one) && first+int'(ways_minus_one)<ENTRIES)begin
                        expected_flags=flags[entry];
                        if(expected_flags[0])expected_backing=tag_for(entry);
                    end
                    if(query_flags[(port*4+way)*3 +:3]!==expected_flags ||
                       query_backing[(port*4+way)*64 +:64]!==expected_backing)
                        $fatal(1,"directory routing differs for port %0d way %0d entry %0d",port,way,entry);
                end
            end
            if(scan_flags!==flags[scan_entry] ||
               scan_backing!==(flags[scan_entry][0] ? tag_for(int'(scan_entry)) : 64'b0))
                $fatal(1,"directory scan differs for entry %0d",scan_entry);
            checked=checked+1;
        end
    endtask

    integer entry,ways;
    initial begin
        for(entry=0;entry<ENTRIES;entry=entry+1)flags[entry]=0;
        clock_edge();reset=0;fill=1;
        for(entry=0;entry<ENTRIES;entry=entry+1)begin
            fill_entry=ENTRY_BITS'(entry);fill_backing=tag_for(entry);
            flags[entry]=3'b001;scan_entry=fill_entry;
            query_first={fill_entry,fill_entry};
            check_queries();
            clock_edge();
        end
        fill=0;
        for(ways=1;ways<=4;ways=ways+1)begin
            ways_minus_one=2'(ways-1);
            for(entry=0;entry<ENTRIES;entry=entry+1)begin
                query_first={ENTRY_BITS'(ENTRIES-1-entry),ENTRY_BITS'(entry)};
                scan_entry=ENTRY_BITS'((entry+3)%ENTRIES);
                check_queries();
            end
        end
        // Two updates use the same bank at distinct rows while another
        // routed write changes the last entry after the current read view.
        retire=3;retire_entries={ENTRY_BITS'(ENTRIES-5),ENTRY_BITS'(ENTRIES-1)};
        retire_flags={3'b101,3'b011};
        issue=1;issue_entries=retire_entries;issue_flags={3'b000,3'b001};
        flags[ENTRIES-1]=3'b011;flags[ENTRIES-5]=3'b101;
        query_first={ENTRY_BITS'(ENTRIES-8),ENTRY_BITS'(ENTRIES-4)};
        check_queries();
        if(!any_pinned || !any_dirty)$fatal(1,"retiring directory summaries absent");
        clock_edge();retire=0;issue=0;
        flags[ENTRIES-1]=3'b001;
        check_queries();
        if(!any_pinned || any_dirty)$fatal(1,"later flag update routed incorrectly");
        query=0;check_queries();
        clear=1;clock_edge();clear=0;
        for(entry=0;entry<ENTRIES;entry=entry+1)flags[entry]=0;
        query=3;check_queries();
        if(any_pinned || any_dirty)$fatal(1,"cache reconfiguration retained flags");
        $display("PASS: cache directory %0d observations, %0d entries",checked,ENTRIES);
        $finish;
    end
endmodule
