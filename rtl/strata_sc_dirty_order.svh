`ifndef STRATA_SC_DIRTY_ORDER_SVH
`define STRATA_SC_DIRTY_ORDER_SVH
// Select the first two entries without a linear priority chain. An outgoing
// line can finish on this boundary, exposing the second entry to prefetch.
module strata_sc_dirty_order #(
    parameter integer ENTRIES=2048,
    localparam integer ENTRY_BITS=ENTRIES>1 ? $clog2(ENTRIES) : 1
) (
    input wire [ENTRIES-1:0] dirty,
    output wire present,multiple,
    output wire [ENTRY_BITS-1:0] first,second
);
    localparam integer LEAVES=1<<ENTRY_BITS;
    localparam integer NODES=2*LEAVES-1;
    wire any_dirty[0:NODES-1],two_dirty[0:NODES-1];
    wire [ENTRY_BITS-1:0] first_dirty[0:NODES-1],second_dirty[0:NODES-1];

    for(genvar entry=0;entry<LEAVES;entry=entry+1)begin:leaf
        localparam integer NODE=LEAVES-1+entry;
        if(entry<ENTRIES)begin:present_entry
            assign any_dirty[NODE]=dirty[entry];
        end else begin:padding
            assign any_dirty[NODE]=1'b0;
        end
        assign two_dirty[NODE]=1'b0;
        assign first_dirty[NODE]=ENTRY_BITS'(entry);
        assign second_dirty[NODE]=0;
    end
    for(genvar node=0;node<LEAVES-1;node=node+1)begin:branch
        localparam integer LEFT=2*node+1,RIGHT=2*node+2;
        assign any_dirty[node]=any_dirty[LEFT] || any_dirty[RIGHT];
        assign two_dirty[node]=two_dirty[LEFT] || two_dirty[RIGHT] ||
            (any_dirty[LEFT] && any_dirty[RIGHT]);
        assign first_dirty[node]=any_dirty[LEFT] ? first_dirty[LEFT] : first_dirty[RIGHT];
        assign second_dirty[node]=two_dirty[LEFT] ? second_dirty[LEFT] :
            any_dirty[LEFT] ? first_dirty[RIGHT] : second_dirty[RIGHT];
    end

    assign present=any_dirty[0];
    assign multiple=two_dirty[0];
    assign first=present ? first_dirty[0] : 0;
    assign second=multiple ? second_dirty[0] : 0;
endmodule
`endif
