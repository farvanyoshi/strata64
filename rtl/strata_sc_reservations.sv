// Cache set exclusions for two simultaneously issued M slots. Fixed lookups
// reserve the issue boundary and the three following core cycles. DMA set or
// all-set reservations end only when the corresponding tag is consumed.
module strata_sc_reservations #(
    parameter integer SET_BITS=11,
    parameter integer TAG_BITS=1,
    localparam integer TAGS=1 << TAG_BITS
) (
    input wire clk,reset,advance,accept_bundle,
    input wire [1:0] active,lookup,dma,all_sets,
    input wire [2*SET_BITS-1:0] issue_sets,
    input wire [2*TAG_BITS-1:0] issue_tags,
    input wire [TAGS-1:0] consume,
    output wire [1:0] conflict,
    output wire quiet
);
    reg [1:0] fixed_valid[0:2];
    reg [2*SET_BITS-1:0] fixed_sets[0:2];
    reg [TAGS-1:0] dma_valid,dma_all_sets;
    reg [SET_BITS-1:0] dma_sets[0:TAGS-1];
    // Consuming a successful wait releases the old generation before issue.
    // The request engine checks generation and success before asserting it.
    wire [TAGS-1:0] retained=dma_valid & ~(advance ? consume : {TAGS{1'b0}});
    assign quiet=!(|retained) && !(|fixed_valid[0]) && !(|fixed_valid[1]) && !(|fixed_valid[2]);

    for(genvar lane=0;lane<2;lane=lane+1)begin:issue
        localparam integer PEER=1-lane;
        wire [SET_BITS-1:0] index=issue_sets[lane*SET_BITS +:SET_BITS];
        wire [TAG_BITS-1:0] tag=issue_tags[lane*TAG_BITS +:TAG_BITS];
        wire peer_conflict=active[PEER] &&
            (all_sets[lane] || all_sets[PEER] || index==issue_sets[PEER*SET_BITS +:SET_BITS] ||
             (dma[lane] && dma[PEER] && tag==issue_tags[PEER*TAG_BITS +:TAG_BITS]));
        wire [5:0] fixed_conflict;
        wire [TAGS-1:0] dma_conflict;
        for(genvar entry=0;entry<6;entry=entry+1)begin:fixed_entry
            assign fixed_conflict[entry]=fixed_valid[entry/2][entry%2] &&
                (all_sets[lane] || index==fixed_sets[entry/2][(entry%2)*SET_BITS +:SET_BITS]);
        end
        for(genvar entry=0;entry<TAGS;entry=entry+1)begin:dma_entry
            assign dma_conflict[entry]=retained[entry] &&
                (all_sets[lane] || dma_all_sets[entry] || index==dma_sets[entry] ||
                 (dma[lane] && tag==TAG_BITS'(entry)));
        end
        assign conflict[lane]=active[lane] && (peer_conflict || (|fixed_conflict) || (|dma_conflict));
    end

    wire issue_accepted=accept_bundle && !(|conflict);
    integer stage,slot;
    always @(posedge clk)begin
        if(reset)begin
            for(stage=0;stage<3;stage=stage+1)fixed_valid[stage]<=0;
            dma_valid<=0;
        end else if(advance)begin
            for(stage=1;stage<3;stage=stage+1)begin
                fixed_valid[stage]<=fixed_valid[stage-1];
                fixed_sets[stage]<=fixed_sets[stage-1];
            end
            fixed_valid[0]<=issue_accepted ? active & lookup : 2'b0;
            fixed_sets[0]<=issue_sets;
            dma_valid<=retained;
            for(slot=0;slot<2;slot=slot+1)begin
                if(issue_accepted && active[slot] && dma[slot])begin
                    dma_valid[issue_tags[slot*TAG_BITS +:TAG_BITS]]<=1;
                    dma_all_sets[issue_tags[slot*TAG_BITS +:TAG_BITS]]<=all_sets[slot];
                    dma_sets[issue_tags[slot*TAG_BITS +:TAG_BITS]]<=issue_sets[slot*SET_BITS +:SET_BITS];
                end
            end
        end
    end
endmodule
