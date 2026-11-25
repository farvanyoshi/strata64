// V1 alias-capture table for a single local-store observer.
// An invalidated entry still occupies capacity. A new scalar destination
// removes the old identity, while a byte writer only clears its valid bit.
module strata_act #(parameter integer WORD_BITS=16) (
    input wire clk,reset,
    input wire [63:0] remove,
    input wire [1:0] install,
    input wire [11:0] install_registers,
    input wire [2*WORD_BITS-1:0] install_addresses,
    input wire [1:0] store,
    input wire [2*WORD_BITS-1:0] store_addresses,
    input wire [1:0] store_vector,
    input wire commit_publication,
    input wire [4:0] commit_count,
    input wire [16*WORD_BITS-1:0] commit_addresses,
    output reg [127:0] generation,
    output reg [63:0] register_valid,
    output reg [64*WORD_BITS-1:0] register_addresses
);
    reg [31:0] occupied, valid, next_occupied, next_valid;
    reg [5:0] owners [0:31], next_owners [0:31];
    reg [WORD_BITS-1:0] addresses [0:31], next_addresses [0:31];
    reg [127:0] identity [0:31], next_identity [0:31], next_generation;
    integer entry, lane, committed, slot;
    reg [4:0] candidate;
    reg free_slot;
    reg [127:0] oldest;
    reg [WORD_BITS-1:0] addr, writer;

    function automatic overlaps(input [WORD_BITS-1:0] probe,
                                input [WORD_BITS-1:0] writer_base,
                                input wide);
        // The verified core has naturally aligned stores. An ordinary
        // subword store invalidates the addressed eight-byte ACT word.
        overlaps=wide ? probe[WORD_BITS-1:2]==writer_base[WORD_BITS-1:2] : probe==writer_base;
    endfunction

    always @* begin
        register_valid=0;
        register_addresses=0;
        for(integer i=0;i<32;i=i+1)
            if(occupied[i] && valid[i])begin
                register_valid[owners[i]]=1;
                register_addresses[owners[i]*WORD_BITS +:WORD_BITS]=addresses[i];
            end
    end

    always @* begin
        next_occupied=occupied;
        next_valid=valid;
        next_generation=generation;
        candidate=0;free_slot=0;oldest=0;addr=0;writer=0;
        for(entry=0;entry<32;entry=entry+1)begin
            next_owners[entry]=owners[entry];
            next_addresses[entry]=addresses[entry];
            next_identity[entry]=identity[entry];
            if(occupied[entry])begin
                if(remove[owners[entry]])begin
                    next_occupied[entry]=0;
                    next_valid[entry]=0;
                end
                addr=addresses[entry];
                for(lane=0;lane<2;lane=lane+1)begin
                    writer=store_addresses[lane*WORD_BITS +:WORD_BITS];
                    if(store[lane] && overlaps(addr,writer,store_vector[lane]))
                        next_valid[entry]=0;
                end
                if(commit_publication)
                    for(committed=0;committed<16;committed=committed+1)
                        if(5'(committed)<commit_count &&
                            addr==commit_addresses[committed*WORD_BITS +:WORD_BITS])
                            next_valid[entry]=0;
            end
        end
        // M0 installs first. M1 observes any slot M0 just occupied.
        for(slot=0;slot<2;slot=slot+1)
            if(install[slot])begin
                candidate=0;free_slot=0;oldest={128{1'b1}};
                for(entry=0;entry<32;entry=entry+1)
                    if(!free_slot)begin
                        if(!next_occupied[entry])begin
                            candidate=5'(entry);
                            free_slot=1;
                        end else if(next_identity[entry]<oldest)begin
                            candidate=5'(entry);
                            oldest=next_identity[entry];
                        end
                    end
                next_generation=next_generation+128'd1;
                next_occupied[candidate]=1;
                next_valid[candidate]=1;
                next_owners[candidate]=install_registers[slot*6 +:6];
                next_addresses[candidate]=install_addresses[slot*WORD_BITS +:WORD_BITS];
                next_identity[candidate]=next_generation;
            end
    end

    always @(posedge clk)begin
        if(reset)begin
            occupied<=0;
            valid<=0;
            generation<=0;
        end else if((|remove) || (|install) || (|store) || commit_publication)begin
            occupied<=next_occupied;
            valid<=next_valid;
            generation<=next_generation;
            for(integer i=0;i<32;i=i+1)begin
                owners[i]<=next_owners[i];
                addresses[i]<=next_addresses[i];
                identity[i]<=next_identity[i];
            end
        end
    end
endmodule
