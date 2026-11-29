// Cache issue and publication around the fetched core's two M slots.
// Port zero occupies the low slice of each packed bus. Advance includes
// modeled stalls/drain; accept_bundle identifies a successful new issue.
module strata_sc_lookup #(
    parameter integer LOCAL_BYTES=524288,
    parameter integer CORES=2,
    parameter integer ENTRY_BITS=11,
    parameter integer TAG_BITS=1,
    localparam integer ENTRIES=1<<ENTRY_BITS,
    localparam integer TAGS=1<<TAG_BITS
) (
    input wire clk,reset,advance,accept_bundle,
    input wire configure,config_standalone,config_poison,core_quiet,config_owned,
    input wire [63:0] config_base,config_word,
    output wire config_candidate_enabled,config_accepted,
    output wire [21:0] config_candidate_bytes,
    output wire [4:0] config_cause,
    output wire [63:0] active_base,
    output wire [3:0] active_line_shift,active_set_shift,
    output wire [2:0] active_ways,
    output wire active_lru,
    output wire [11:0] active_entries,
    output wire [21:0] active_bytes,
    output wire quiet,pending,any_dirty,any_pinned,
    input wire [1:0] probe_active,probe_dword,probe_address_poison,probe_store_poison,probe_epoch_permitted,
    input wire [5:0] probe_kind,
    input wire [127:0] probe_addresses,probe_store_data,
    input wire [11:0] probe_scalar,
    input wire [7:0] probe_predicate,
    input wire [2*TAG_BITS-1:0] probe_tags,
    input wire [9:0] probe_local_causes,probe_remote_causes,
    output wire [9:0] probe_causes,
    output wire [1:0] probe_address_valid,
    output wire [127:0] probe_fault_addresses,
    output wire [21:0] probe_sets,probe_global_bytes,
    output wire [127:0] probe_global_starts,probe_lease_bases,
    output wire [43:0] probe_lease_bytes,
    output wire [1:0] probe_lease_write,
    output wire [7:0] probe_regions,
    output wire [1:0] probe_hits,probe_victim_resident,probe_victim_dirty,
    output wire [3:0] probe_victim_ways,
    output wire [21:0] probe_victim_entries,
    output wire [127:0] probe_victim_local,probe_victim_backing,
    output wire [15:0] probe_ranks,
    output wire [3:0] probe_heads,
    input wire [1:0] transfer_ready,
    output wire [1:0] transfer_issue,
    input wire [TAGS-1:0] consume,
    input wire fill_install,
    input wire [ENTRY_BITS-1:0] fill_set,
    input wire [1:0] fill_way,
    input wire [63:0] fill_backing,
    input wire writeback_clear,
    input wire [ENTRY_BITS-1:0] writeback_entry,scan_entry,
    output wire [63:0] scan_backing,
    output wire [2:0] scan_flags,
    output wire [ENTRIES-1:0] dirty_entries,
    output wire [1:0] local_read,
    output wire [127:0] local_read_address,
    input wire [127:0] local_read_word,
    output wire [1:0] retire,retire_miss,retire_scalar_write,retire_predicate_write,retire_store,
    output wire [11:0] retire_scalar,
    output wire [7:0] retire_predicate,retire_store_bytes,
    output wire [127:0] retire_address,retire_value
);
    wire probes_valid=probe_causes==0;
    wire issue=!reset && advance && accept_bundle && probes_valid && config_cause==0;
    strata_sc_config #(.LOCAL_BYTES(LOCAL_BYTES),.ENTRY_BITS(ENTRY_BITS)) configuration(
        .clk(clk),.reset(reset),.advance(advance),.accept_bundle(accept_bundle && probes_valid),
        .configure(configure),.standalone(config_standalone && probe_active==0),
        .operand_poison(config_poison),.core_quiet(core_quiet),.cache_quiet(quiet),
        .any_dirty(any_dirty),.any_pinned(any_pinned),.reserved_range(config_owned),
        .requested_base(config_base),.requested_word(config_word),
        .candidate_enabled(config_candidate_enabled),.candidate_bytes(config_candidate_bytes),
        .cause(config_cause),.accepted_config(config_accepted),
        .active_base(active_base),.active_line_shift(active_line_shift),.active_set_shift(active_set_shift),
        .active_ways(active_ways),.active_lru(active_lru),.active_entries(active_entries),.active_bytes(active_bytes)
    );

    wire [1:0] lookups,stores,transfers,all_sets,conflict,hit_pinned,manage;
    wire [5:0] management_flags;
    wire [3:0] hit_ways;
    wire [21:0] hit_entries;
    wire [2*ENTRY_BITS-1:0] selected_sets,first_entries,management_entries;
    assign transfer_issue=probe_active & transfers & {2{issue}};
    assign local_read=probe_active & lookups & ~stores & probe_hits & {2{issue}};
    strata_sc_reservations #(.SET_BITS(ENTRY_BITS),.TAG_BITS(TAG_BITS)) reservations(
        .clk(clk),.reset(reset),.advance(advance),.accept_bundle(issue),
        .active(probe_active),.lookup(lookups),.dma(transfers),.all_sets(all_sets),
        .issue_sets(selected_sets),.issue_tags(probe_tags),.consume(consume),.conflict(conflict),.quiet(quiet)
    );

    wire [511:0] backing;
    wire [23:0] flags;
    for(genvar lane=0;lane<2;lane=lane+1)begin:probes
        wire [10:0] first_entry;
        assign selected_sets[lane*ENTRY_BITS +:ENTRY_BITS]=ENTRY_BITS'(probe_sets[lane*11 +:11]);
        assign first_entries[lane*ENTRY_BITS +:ENTRY_BITS]=ENTRY_BITS'(first_entry);
        assign management_entries[lane*ENTRY_BITS +:ENTRY_BITS]=ENTRY_BITS'(hit_entries[lane*11 +:11]);
        wire unused_truncated_entry = &{1'b0,first_entry};
        strata_sc_probe #(.LOCAL_BYTES(LOCAL_BYTES),.CORES(CORES)) probe(
            .active(probe_active[lane]),.dword(probe_dword[lane]),.address_poison(probe_address_poison[lane]),
            .store_poison(probe_store_poison[lane]),.epoch_permitted(probe_epoch_permitted[lane]),
            .reservation_conflict(conflict[lane]),.transfer_ready(transfer_ready[lane]),
            .local_cause(probe_local_causes[lane*5 +:5]),.remote_cause(probe_remote_causes[lane*5 +:5]),
            .operation(probe_kind[lane*3 +:3]),.address(probe_addresses[lane*64 +:64]),
            .active_base(active_base),.active_line_shift(active_line_shift),.active_set_shift(active_set_shift),
            .active_ways(active_ways),.active_bytes(active_bytes),.active_lru(active_lru),
            .set_backing(backing[lane*256 +:256]),.set_flags(flags[lane*12 +:12]),
            .lru_ranks(probe_ranks[lane*8 +:8]),.rr_head(probe_heads[lane*2 +:2]),
            .lookup(lookups[lane]),.store(stores[lane]),.transfer(transfers[lane]),.all_sets(all_sets[lane]),
            .set_index(probe_sets[lane*11 +:11]),.first_entry(first_entry),
            .global_start(probe_global_starts[lane*64 +:64]),.lease_base(probe_lease_bases[lane*64 +:64]),
            .global_bytes(probe_global_bytes[lane*11 +:11]),.lease_bytes(probe_lease_bytes[lane*22 +:22]),
            .lease_write(probe_lease_write[lane]),.region(probe_regions[lane*4 +:4]),
            .hit(probe_hits[lane]),.hit_pinned(hit_pinned[lane]),.hit_way(hit_ways[lane*2 +:2]),
            .victim_way(probe_victim_ways[lane*2 +:2]),.hit_entry(hit_entries[lane*11 +:11]),
            .victim_entry(probe_victim_entries[lane*11 +:11]),.hit_address(local_read_address[lane*64 +:64]),
            .victim_local(probe_victim_local[lane*64 +:64]),.victim_backing(probe_victim_backing[lane*64 +:64]),
            .victim_resident(probe_victim_resident[lane]),.victim_dirty(probe_victim_dirty[lane]),
            .management_write(manage[lane]),.management_flags(management_flags[lane*3 +:3]),
            .cause(probe_causes[lane*5 +:5]),.cause_address_valid(probe_address_valid[lane]),
            .cause_address(probe_fault_addresses[lane*64 +:64])
        );
    end

    wire [1:0] retire_hit;
    wire [21:0] retire_sets,retire_entries;
    wire [3:0] retire_ways;
    wire [5:0] retire_flags;
    strata_sc_lookup_pipe timing(
        .clk(clk),.reset(reset),.advance(advance),.issue(probe_active & lookups & {2{issue}}),
        .issue_store(stores),.issue_dword(probe_dword),.issue_hit(probe_hits),.issue_pinned(hit_pinned),
        .issue_set(probe_sets),.issue_entry(hit_entries),.issue_way(hit_ways),
        .issue_scalar(probe_scalar),.issue_predicate(probe_predicate),
        .issue_address(local_read_address),.issue_store_data(probe_store_data),.local_read_word(local_read_word),
        .pending(pending),.retire(retire),.retire_hit(retire_hit),
        .retire_scalar_write(retire_scalar_write),.retire_predicate_write(retire_predicate_write),
        .retire_store(retire_store),.retire_miss(retire_miss),
        .retire_set(retire_sets),.retire_entry(retire_entries),.retire_way(retire_ways),
        .retire_flags(retire_flags),.retire_scalar(retire_scalar),.retire_predicate(retire_predicate),
        .retire_store_bytes(retire_store_bytes),.retire_address(retire_address),.retire_value(retire_value)
    );

    // The transfer engine confirms generation, consuming wait and line data.
    // Reject a physical set/way outside the currently configured geometry.
    wire [11:0] sets=12'd1<<active_set_shift;
    wire fill_live=!reset && advance && fill_install && 12'(fill_set)<sets && {1'b0,fill_way}<active_ways;
    wire [ENTRY_BITS-1:0] fill_entry=fill_set*ENTRY_BITS'(active_ways)+ENTRY_BITS'(fill_way);
    wire clear_live=!reset && advance && writeback_clear && 12'(writeback_entry)<active_entries;
    wire [1:0] ways_minus_one=active_ways[1:0]-2'd1;
    wire [3*ENTRY_BITS-1:0] directory_retires={writeback_entry,ENTRY_BITS'(retire_entries[21:11]),
        ENTRY_BITS'(retire_entries[10:0])};
    strata_sc_directory #(.ENTRY_BITS(ENTRY_BITS)) directory(
        .clk(clk),.reset(reset),.clear(config_accepted),
        .query(probe_active & {2{active_ways!=0}}),.ways_minus_one(ways_minus_one),
        .query_first(first_entries),.query_backing(backing),.query_flags(flags),
        .scan_entry(scan_entry),.scan_backing(scan_backing),.scan_flags(scan_flags),
        .any_pinned(any_pinned),.any_dirty(any_dirty),.dirty_entries(dirty_entries),
        .fill(fill_live),.fill_entry(fill_entry),.fill_backing(fill_backing),
        .retire({clear_live,retire_store}),.retire_entries(directory_retires),.retire_flags(retire_flags),
        .issue(manage & probe_active & {2{issue}}),.issue_entries(management_entries),.issue_flags(management_flags)
    );

    wire [2:0] touch={fill_live,retire_hit};
    wire [3*ENTRY_BITS-1:0] order_sets={fill_set,ENTRY_BITS'(retire_sets[21:11]),
        ENTRY_BITS'(retire_sets[10:0])};
    wire [5:0] touch_ways={fill_way,retire_ways};
    wire [23:0] old_ranks,next_ranks;
    wire [5:0] old_heads,next_heads;
    wire unused_truncated_retires = &{1'b0,retire_sets,retire_entries};
    strata_sc_order_state #(.SET_BITS(ENTRY_BITS)) replacement(
        .clk(clk),.reset(reset),.clear(config_accepted),
        .query_sets(selected_sets),.query_ranks(probe_ranks),.query_heads(probe_heads),
        .retire(touch),.retire_sets(order_sets),.retire_next_ranks(next_ranks),.retire_next_heads(next_heads),
        .retire_old_ranks(old_ranks),.retire_old_heads(old_heads)
    );
    for(genvar port=0;port<3;port=port+1)begin:order_updates
        localparam integer PORT=port;
        wire unused_hit,unused_hit_dirty,unused_hit_pinned,unused_pin,unused_victim,unused_resident,unused_dirty;
        wire [1:0] unused_hit_way,unused_victim_way;
        wire [63:0] unused_address;
        strata_sc_ways order_update(
            .ways_minus_one(ways_minus_one),.lru(active_lru),.address(64'b0),
            .way_addresses(256'b0),.way_valid(4'b1111),.way_dirty(4'b0),.way_pinned(4'b0),
            .lru_ranks(old_ranks[PORT*8 +:8]),.rr_head(old_heads[PORT*2 +:2]),
            .touch(touch[PORT]),.touch_fill(PORT==2),.touch_way(touch_ways[PORT*2 +:2]),
            .hit(unused_hit),.hit_way(unused_hit_way),.hit_dirty(unused_hit_dirty),
            .hit_pinned(unused_hit_pinned),.can_pin(unused_pin),.victim_available(unused_victim),
            .victim_way(unused_victim_way),.victim_resident(unused_resident),.victim_dirty(unused_dirty),
            .victim_address(unused_address),.next_lru_ranks(next_ranks[PORT*8 +:8]),.next_rr_head(next_heads[PORT*2 +:2])
        );
    end
endmodule
