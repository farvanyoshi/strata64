// Replacement order for up to 2048 sets. Port zero occupies the low bits.
// Retiring operations read registered order. Current issue reads also forward
// retirement values from this boundary, so retirement never depends on itself.
module strata_sc_order_state #(
    parameter integer SET_BITS=11,
    localparam integer SETS=1<<SET_BITS
) (
    input wire clk,reset,clear,
    input wire [2*SET_BITS-1:0] query_sets,
    output wire [15:0] query_ranks,
    output wire [3:0] query_heads,
    input wire [2:0] retire,
    input wire [3*SET_BITS-1:0] retire_sets,
    input wire [23:0] retire_next_ranks,
    input wire [5:0] retire_next_heads,
    output wire [23:0] retire_old_ranks,
    output wire [5:0] retire_old_heads
);
    localparam [9:0] INITIAL_ORDER={2'd0,2'd3,2'd2,2'd1,2'd0};
    reg [9:0] order_by_set[0:SETS-1];
    reg [SETS-1:0] written;

    wire [SET_BITS-1:0] retiring_set[0:2];
    wire [9:0] next_order[0:2];
    for(genvar port=0;port<3;port=port+1)begin:retirement
        assign retiring_set[port]=retire_sets[port*SET_BITS +:SET_BITS];
        assign next_order[port]={retire_next_heads[port*2 +:2],retire_next_ranks[port*8 +:8]};
        wire [SET_BITS-1:0] set_number=retiring_set[port];
        assign {retire_old_heads[port*2 +:2],retire_old_ranks[port*8 +:8]}=
            written[set_number] ? order_by_set[set_number] : INITIAL_ORDER;
    end

    for(genvar port=0;port<2;port=port+1)begin:queries
        wire [SET_BITS-1:0] set_number=query_sets[port*SET_BITS +:SET_BITS];
        wire [2:0] forwards;
        for(genvar writer=0;writer<3;writer=writer+1)begin:matching_retirement
            assign forwards[writer]=retire[writer] && set_number==retiring_set[writer];
        end
        assign {query_heads[port*2 +:2],query_ranks[port*8 +:8]}=
            forwards[2] ? next_order[2] : forwards[1] ? next_order[1] :
            forwards[0] ? next_order[0] : written[set_number] ? order_by_set[set_number] : INITIAL_ORDER;
    end

    // Accepted retirements name distinct sets. Clear discards all stored
    // order at the edge without resetting the payload memory.
    always @(posedge clk)begin
        if(reset || clear)written<=0;
        else begin
            for(integer port=0;port<3;port=port+1)begin
                if(retire[port])begin
                    written[retiring_set[port]]<=1;
                    order_by_set[retiring_set[port]]<=next_order[port];
                end
            end
        end
    end
endmodule
