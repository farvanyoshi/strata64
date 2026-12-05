module tb_sc_tag_bank #(
    parameter integer ROW_BITS=9
);
    localparam integer ROWS=1 << ROW_BITS;
    reg clk=0,reset=1,clear=0,fill=0;
    reg [3*ROW_BITS-1:0] read_rows=0;
    wire [191:0] read_backing;
    wire [8:0] read_flags;
    wire [ROW_BITS-1:0] scan_row=read_rows[2*ROW_BITS +:ROW_BITS];
    wire any_pinned,any_dirty;
    wire [ROWS-1:0] dirty_rows;
    reg [ROW_BITS-1:0] fill_row=0;
    reg [63:0] fill_backing=0;
    reg [2:0] retire=0;
    reg [3*ROW_BITS-1:0] retire_rows=0;
    reg [5:0] retire_flags=0;
    reg [1:0] issue=0;
    reg [2*ROW_BITS-1:0] issue_rows=0;
    reg [5:0] issue_flags=0;
    strata_sc_tag_bank #(.ROW_BITS(ROW_BITS)) dut(
        .read_rows(read_rows[0 +:2*ROW_BITS]),.read_backing(read_backing[127:0]),.read_flags(read_flags[5:0]),
        .scan_row(scan_row),.scan_backing(read_backing[191:128]),.scan_flags(read_flags[8:6]),.*
    );

    reg [66:0] model[0:ROWS-1];
    integer checked=0;
    task automatic clock_edge;
        begin #2;clk=1;#2;clk=0;end
    endtask
    task automatic observe;
        integer row,reader;
        reg [66:0] value;
        reg expected_dirty,expected_pinned;
        begin
            #1;
            for(reader=0;reader<3;reader=reader+1)begin
                row=int'(read_rows[reader*ROW_BITS +:ROW_BITS]);
                value=model[row][64] ? model[row] : 67'b0;
                if({read_flags[reader*3 +:3],read_backing[reader*64 +:64]}!==value)
                    $fatal(1,"directory contents at row %0d differ",row);
            end
            expected_dirty=0;expected_pinned=0;
            for(row=0;row<ROWS;row=row+1)begin
                expected_dirty=expected_dirty || (model[row][64] && model[row][65]);
                if(dirty_rows[row]!==(model[row][64] && model[row][65]))
                    $fatal(1,"dirty bitmap differs at row %0d",row);
                expected_pinned=expected_pinned || (model[row][64] && model[row][66]);
            end
            if(any_dirty!==expected_dirty || any_pinned!==expected_pinned)
                $fatal(1,"directory summary differs at check %0d",checked);
            checked=checked+1;
        end
    endtask
    task automatic step;
        integer port,row;
        begin
            if(fill)model[fill_row]={3'b001,fill_backing};
            for(port=0;port<2;port=port+1)
                if(retire[port])
                    model[retire_rows[port*ROW_BITS +:ROW_BITS]][66:64]=retire_flags[port*3 +:3];
            if(retire[2])model[retire_rows[2*ROW_BITS +:ROW_BITS]][65]=0;
            observe();
            for(port=0;port<2;port=port+1)
                if(issue[port])
                    model[issue_rows[port*ROW_BITS +:ROW_BITS]][66:64]=issue_flags[port*3 +:3];
            if(clear)for(row=0;row<ROWS;row=row+1)model[row][66:64]=0;
            clock_edge();
            fill=0;retire=0;issue=0;clear=0;
            observe();
        end
    endtask

    integer row;
    initial begin
        for(row=0;row<ROWS;row=row+1)model[row]=0;
        clock_edge();reset=0;
        // Fill at the highest bank row and pin on that same issue boundary.
        fill=1;fill_row=ROW_BITS'(ROWS-1);fill_backing=64'h1000_0000_0000_0100;
        read_rows={ROW_BITS'(0),fill_row,fill_row};
        issue=1;issue_rows[0 +:ROW_BITS]=fill_row;issue_flags[2:0]=3'b101;
        step();
        // Retiring effects are visible before an issue-time invalidation.
        retire=1;retire_rows[0 +:ROW_BITS]=fill_row;retire_flags[2:0]=3'b011;
        issue=1;issue_flags[2:0]=3'b0;
        step();
        for(row=0;row<ROWS;row=row+1)begin
            fill=1;fill_row=ROW_BITS'(row);fill_backing=64'h1000_0000_0000_0000+64'(128*row);
            read_rows={ROW_BITS'((row+1)%ROWS),fill_row,ROW_BITS'(row/2)};
            step();
        end
        issue=3;issue_rows={ROW_BITS'(1),ROW_BITS'(2)};issue_flags={3'b101,3'b111};
        step();
        // Two retiring stores dirty distinct rows while writeback cleans a
        // third. Fill another row in the same bank and pin on the next edge.
        retire=3'b111;retire_rows={ROW_BITS'(2),ROW_BITS'(1),ROW_BITS'(0)};
        retire_flags={3'b111,3'b011};
        fill=1;fill_row=ROW_BITS'(ROWS-1);fill_backing=64'h1000_0000_0000_a000;
        issue=3;issue_rows={fill_row,ROW_BITS'(0)};issue_flags={3'b101,3'b111};
        read_rows=retire_rows;
        step();
        read_rows={fill_row,ROW_BITS'(0),ROW_BITS'(2)};
        observe();
        clear=1;step();
        $display("PASS: cache tag bank %0d observations, %0d rows",checked,ROWS);
        $finish;
    end
endmodule
