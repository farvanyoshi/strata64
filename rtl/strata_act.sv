// V1 alias-capture table for a single local-store observer.
// An invalidated record still occupies a slot. A new scalar destination
// removes its previous record, while a byte writer clears only validity.
module strata_act #(parameter integer WORD_BITS=16) (
    input wire clk,reset,
    input wire [63:0] remove,
    input wire [1:0] install,
    input wire [11:0] install_registers,
    input wire [2*WORD_BITS-1:0] install_addresses,
    input wire [1:0] store,
    input wire [2*WORD_BITS-1:0] store_addresses,
    input wire [1:0] store_vector,
    input wire host_store,
    input wire [WORD_BITS-1:0] host_address,
    input wire commit_publication,
    input wire [4:0] commit_count,
    input wire [16*WORD_BITS-1:0] commit_addresses,
    output reg [127:0] generation,
    output reg [63:0] register_valid,
    output reg [64*WORD_BITS-1:0] register_addresses
);
    reg [31:0] occupied, valid;
    reg [5:0] owners [0:31];
    reg [WORD_BITS-1:0] addresses [0:31];
    (* keep *) reg [127:0] identity [0:31];
    // The age mask records the occupied entries older than an entry.
    // Eviction uses that relation independently of the wide identity counter.
    reg [31:0] older [0:31];
    wire [31:0] kept, oldest_first, oldest_second;

    function automatic [31:0] lowest_slot(input [31:0] mask);
        lowest_slot=mask & (32'd0-mask);
    endfunction

    function automatic overlaps(input [WORD_BITS-1:0] probe,
                                input [WORD_BITS-1:0] writer_base,
                                input wide);
        // A naturally aligned byte/half/word store affects one ACT word.
        overlaps=wide ? probe[WORD_BITS-1:2]==writer_base[WORD_BITS-1:2] : probe==writer_base;
    endfunction

    wire [31:0] take_first=install[0] ?
        lowest_slot((&kept) ? oldest_first : ~kept) : 32'b0;
    wire [31:0] vacant_second=~(kept | take_first);
    wire [31:0] take_second=install[1] ?
        lowest_slot((|vacant_second) ? vacant_second : oldest_second) : 32'b0;
    wire [31:0] remaining=kept & ~(take_first | take_second);
    wire [127:0] first_serial=generation+128'd1;
    wire [127:0] second_serial=first_serial+{127'b0,install[0]};

    always @* begin
        register_valid=0;
        register_addresses=0;
        for(integer i=0;i<32;i=i+1)
            if(occupied[i] && valid[i])begin
                register_valid[owners[i]]=1;
                register_addresses[owners[i]*WORD_BITS +:WORD_BITS]=addresses[i];
            end
    end

    always @(posedge clk)
        if(reset)generation<=0;
        else if(|install)generation<=install[1] ? second_serial : first_serial;

    for(genvar entry=0;entry<32;entry=entry+1)begin:records
        wire unused_snapshot_identity = &{1'b0,identity[entry]};
        assign kept[entry]=occupied[entry] && !remove[owners[entry]];
        assign oldest_first[entry]=kept[entry] && !(|(older[entry] & kept));
        assign oldest_second[entry]=kept[entry] && !take_first[entry] &&
            !(|(older[entry] & kept & ~take_first));

        reg invalidated;
        always @* begin
            invalidated=host_store && addresses[entry]==host_address;
            for(integer m=0;m<2;m=m+1)
                if(store[m] && overlaps(addresses[entry],store_addresses[m*WORD_BITS +:WORD_BITS],
                                        store_vector[m]))invalidated=1;
            for(integer c=0;c<16;c=c+1)
                if(commit_publication && 5'(c)<commit_count &&
                    addresses[entry]==commit_addresses[c*WORD_BITS +:WORD_BITS])invalidated=1;
        end

        always @(posedge clk)begin
            if(reset)begin
                occupied[entry]<=0;
                valid[entry]<=0;
                older[entry]<=0;
            end else if(take_second[entry])begin
                owners[entry]<=install_registers[11:6];
                addresses[entry]<=install_addresses[WORD_BITS +:WORD_BITS];
                identity[entry]<=second_serial;
                older[entry]<=remaining | take_first;
                occupied[entry]<=1;
                valid[entry]<=1;
            end else if(take_first[entry])begin
                owners[entry]<=install_registers[5:0];
                addresses[entry]<=install_addresses[0 +:WORD_BITS];
                identity[entry]<=first_serial;
                older[entry]<=remaining;
                occupied[entry]<=1;
                valid[entry]<=1;
            end else begin
                older[entry]<=older[entry] & remaining;
                occupied[entry]<=remaining[entry];
                valid[entry]<=remaining[entry] && valid[entry] && !invalidated;
            end
        end
    end
endmodule
