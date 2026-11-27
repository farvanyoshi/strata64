module tb_sc_ways;
    reg [1:0] ways_minus_one,rr_head,touch_way;
    reg lru,touch,touch_fill;
    reg [63:0] address;
    reg [255:0] way_addresses;
    reg [3:0] way_valid,way_dirty,way_pinned;
    reg [7:0] lru_ranks;
    wire hit,hit_dirty,hit_pinned,can_pin;
    wire [1:0] hit_way,victim_way,next_rr_head;
    wire victim_available,victim_resident,victim_dirty;
    wire [63:0] victim_address;
    wire [7:0] next_lru_ranks;

    strata_sc_ways dut(.*);
    integer checks=0;

    task automatic check;
        integer count,found,victim,used,first,way,rank_after;
        integer order[0:3];
        bit pin_allowed,resident,dirty;
        reg [63:0] backing;
        reg [7:0] expected_ranks;
        reg [1:0] expected_rr;
        begin
            count=int'(ways_minus_one)+1;
            used=0;
            // Build a list from oldest to newest by visiting rank buckets.
            for(integer rank=0;rank<4;rank=rank+1)
                for(integer i=0;i<count;i=i+1)
                    if(int'(lru_ranks[i*2 +:2])==rank)begin
                        order[used]=i;
                        used=used+1;
                    end

            found=-1;
            for(integer i=0;i<count;i=i+1)
                if(found<0 && way_valid[i] && way_addresses[i*64 +:64]==address)found=i;
            pin_allowed=found>=0;
            for(integer i=0;i<count;i=i+1)
                if(way_pinned[i] && i!=found)pin_allowed=0;

            victim=-1;
            for(integer i=0;i<count;i=i+1)
                if(victim<0 && !way_valid[i] && !way_pinned[i])victim=i;
            first=int'(rr_head)<count ? int'(rr_head) : 0;
            if(victim<0)begin
                for(integer i=0;i<count;i=i+1)begin
                    way=lru ? order[i] : (first+i)%count;
                    if(victim<0 && !way_pinned[way])victim=way;
                end
            end
            resident=victim>=0 && way_valid[victim];
            dirty=resident && way_dirty[victim];
            backing=resident ? way_addresses[victim*64 +:64] : 64'b0;

            expected_ranks=lru_ranks;
            expected_rr=rr_head;
            way=int'(touch_way);
            if(touch && way<count && (touch_fill || way_valid[way]))begin
                if(lru)begin
                    rank_after=0;
                    for(integer i=0;i<count;i=i+1)
                        if(order[i]!=way)begin
                            expected_ranks[order[i]*2 +:2]=2'(rank_after);
                            rank_after=rank_after+1;
                        end
                    expected_ranks[way*2 +:2]=2'(rank_after);
                end else if(touch_fill)expected_rr=2'((way+1)%count);
            end

            #1;
            if(hit!==(found>=0) || hit_way!==2'(found<0 ? 0 : found) ||
               hit_dirty!==(found>=0 && way_dirty[found]) ||
               hit_pinned!==(found>=0 && way_pinned[found]) || can_pin!==pin_allowed)
                $fatal(1,"lookup/pin ways=%0d addr=%h valid=%b pinned=%b found=%0d expected=%0d",
                    count,address,way_valid,way_pinned,hit ? int'(hit_way) : -1,found);
            if(victim_available!==(victim>=0) || victim_way!==2'(victim<0 ? 0 : victim) ||
               victim_resident!==resident || victim_dirty!==dirty || victim_address!==backing)
                $fatal(1,"victim ways=%0d lru=%b valid=%b pinned=%b ranks=%h rr=%0d found=%0d expected=%0d",
                    count,lru,way_valid,way_pinned,lru_ranks,rr_head,
                    victim_available ? int'(victim_way) : -1,victim);
            if(next_lru_ranks!==expected_ranks || next_rr_head!==expected_rr)
                $fatal(1,"touch ways=%0d lru=%b ranks=%h rr=%0d touch=%b fill=%b way=%0d got=%h/%0d expected=%h/%0d",
                    count,lru,lru_ranks,rr_head,touch,touch_fill,touch_way,
                    next_lru_ranks,next_rr_head,expected_ranks,expected_rr);
            checks=checks+1;
        end
    endtask

    initial begin
        // Identical low address bits from different backing regions are
        // distinct tags. One address also differs above the low byte.
        way_addresses={64'h2001_0000_0000_0080,64'h2001_0000_0000_0040,
                       64'h1000_0000_0000_0040,64'h0000_0000_0000_0040};
        touch=0;
        touch_fill=0;
        touch_way=0;
        for(integer count=1;count<=4;count=count+1)begin
            ways_minus_one=2'(count-1);
            for(integer policy=0;policy<2;policy=policy+1)begin
                lru=1'(policy);
                for(integer head=0;head<4;head=head+1)begin
                    rr_head=2'(head);
                    for(integer present=0;present<16;present=present+1)begin
                        way_valid=4'(present);
                        for(integer pins=0;pins<16;pins=pins+1)begin
                            way_pinned=4'(pins);
                            way_dirty=4'(present+3*pins+head);
                            lru_ranks=8'(17*present+37*pins+11*head);
                            for(integer query=0;query<5;query=query+1)begin
                                address=query<4 ? way_addresses[query*64 +:64] : 64'h0080;
                                check();
                            end
                        end
                    end
                end
            end
        end

        // Exercise every four-way rank tuple and touch both present and
        // absent ways, while the independent current lookup misses.
        touch=1;
        address=64'h0080;
        way_pinned=0;
        way_dirty=4'b1010;
        for(integer count=1;count<=4;count=count+1)begin
            ways_minus_one=2'(count-1);
            rr_head=ways_minus_one;
            for(integer policy=0;policy<2;policy=policy+1)begin
                lru=1'(policy);
                for(integer ranks=0;ranks<256;ranks=ranks+1)begin
                    lru_ranks=8'(ranks);
                    way_valid=4'(ranks);
                    for(integer way=0;way<4;way=way+1)begin
                        touch_way=2'(way);
                        touch_fill=0;
                        check();
                        touch_fill=1;
                        check();
                    end
                end
            end
        end

        ways_minus_one=2'd3;
        lru=1;
        address=way_addresses[63:0];
        way_addresses[127:64]=address;
        way_valid=4'b1111;
        way_dirty=4'b0010;
        way_pinned=4'b0010;
        lru_ranks=8'b11_10_01_00;
        touch=0;
        check();

        // The previously resident way remains in its age position after
        // invalidation, although the next fill prefers its empty slot.
        way_valid[1]=0;
        way_pinned[1]=0;
        check();
        $display("PASS: software-cache way policy (%0d cases)",checks);
        $finish;
    end
endmodule
