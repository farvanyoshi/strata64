// Tag lookup, replacement selection and ordering for one configured set.
// Way zero occupies the low bits of each packed input. The caller supplies
// aligned backing addresses and separately checks geometry and reservation.
// A fill uses the victim result on an allocatable miss.
module strata_sc_ways (
    input wire [1:0] ways_minus_one,
    input wire lru,
    input wire [63:0] address,
    input wire [255:0] way_addresses,
    input wire [3:0] way_valid,way_dirty,way_pinned,
    input wire [7:0] lru_ranks,
    input wire [1:0] rr_head,

    // These inputs name an earlier lookup's visible hit or a published fill.
    input wire touch,touch_fill,
    input wire [1:0] touch_way,
    output reg hit,
    output reg [1:0] hit_way,
    output wire hit_dirty,hit_pinned,can_pin,
    output reg victim_available,
    output reg [1:0] victim_way,
    output wire victim_resident,victim_dirty,
    output wire [63:0] victim_address,
    output reg [7:0] next_lru_ranks,
    output reg [1:0] next_rr_head
);
    wire [3:0] enabled={ways_minus_one==2'd3,ways_minus_one>=2'd2,ways_minus_one>=2'd1,1'b1};
    wire [3:0] matching;
    wire [3:0] age_key[0:3],victim_score[0:3];
    wire [2:0] ways={1'b0,ways_minus_one}+3'd1;
    wire [2:0] rr_start=rr_head<=ways_minus_one ? {1'b0,rr_head} : 3'd0;

    for(genvar way=0;way<4;way=way+1)begin:way_facts
        localparam [1:0] INDEX=2'(way);
        wire [1:0] rank=lru_ranks[way*2 +:2];
        wire [2:0] index={1'b0,INDEX};
        wire [2:0] distance=index>=rr_start ? index-rr_start : ways+index-rr_start;
        assign matching[way]=enabled[way] && way_valid[way] &&
            way_addresses[way*64 +:64]==address;
        assign age_key[way]={rank,INDEX};
        // All invalid candidates precede all resident candidates.
        assign victim_score[way]=way_valid[way] ? {1'b1,(lru ? {1'b0,rank} : distance)} : 4'b0;
    end

    reg [3:0] best_score;
    always @* begin
        hit=0;
        hit_way=0;
        victim_available=0;
        victim_way=0;
        best_score=4'b1111;
        for(integer way=0;way<4;way=way+1)begin
            if(matching[way] && !hit)begin
                hit=1;
                hit_way=2'(way);
            end
            if(enabled[way] && !way_pinned[way] && victim_score[way]<best_score)begin
                victim_available=1;
                victim_way=2'(way);
                best_score=victim_score[way];
            end
        end
    end

    assign hit_dirty=hit && way_dirty[hit_way];
    assign hit_pinned=hit && way_pinned[hit_way];
    assign can_pin=hit && (enabled & way_pinned & ~(4'b0001<<hit_way))==0;
    assign victim_resident=victim_available && way_valid[victim_way];
    assign victim_dirty=victim_resident && way_dirty[victim_way];
    assign victim_address=victim_resident ? way_addresses[victim_way*64 +:64] : 64'b0;

    always @* begin
        next_lru_ranks=lru_ranks;
        next_rr_head=rr_head;
        if(touch && enabled[touch_way] && (touch_fill || way_valid[touch_way]))begin
            if(lru)begin
                // Rank the remaining ways in their prior stable order, then
                // make the touched way most recent, even if ranks were tied.
                for(integer way=0;way<4;way=way+1)begin
                    if(enabled[way])begin
                        if(2'(way)==touch_way)next_lru_ranks[way*2 +:2]=ways_minus_one;
                        else begin
                            next_lru_ranks[way*2 +:2]=0;
                            for(integer other=0;other<4;other=other+1)
                                if(enabled[other] && 2'(other)!=touch_way && age_key[other]<age_key[way])
                                    next_lru_ranks[way*2 +:2]=next_lru_ranks[way*2 +:2]+2'd1;
                        end
                    end
                end
            end else if(touch_fill)
                next_rr_head=touch_way==ways_minus_one ? 2'd0 : touch_way+2'd1;
        end
    end
endmodule
