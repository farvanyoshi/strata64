// Fetched-core execution stage: two M slots, two I slots and optional V1 F and X slots.
// The host loads only executable bytes verified for the selected feature profile.
module strata_scalar_issue #(parameter integer LOCAL_BYTES=524288, parameter integer CODE_WORDS=32768,
    parameter bit V1_ENCODING=0,
    parameter bit V1_VECTOR=0,
    parameter bit V1_CRYPTO=0,
    parameter bit V1_X=0,
    parameter bit V1_F=0,
    parameter bit V1_FP=0,
    parameter bit V1_APPROX=0,
    parameter bit V1_BASE=0,
    parameter bit V1_ROTATE=0,
    parameter bit V1_SSB=0,
    parameter bit V1_POISON=0,
    parameter bit V1_ACT=0,
    parameter bit V1_TRAP=0,
    parameter bit V1_HANDLER=0,
    parameter bit V1_REPAIR=0,
    parameter bit V1_ERET=0,
    parameter bit V1_ASYNC=0,
    parameter bit V1_DMA=0,
    parameter bit V1_DMA_PUT=0,
    parameter bit V1_DMA_LIST=0,
    parameter bit V1_DMA_COPY=0,
    parameter bit V1_IFETCH=0,
    parameter bit V1_CACHE=0
) (
    input wire clk, input wire reset, input wire startup_boundary,
    input wire [31:0] bootstrap_pc,
    input wire [31:0] handler_entry,
    input wire [63:0] handler_stack_floor,handler_stack_top,
    output wire dispatch_handler,
    output wire [31:0] dispatch_pc,
    output reg handler_active,
    input wire debug_suspended,
    output wire [15:0] debug_predicates,
    output reg [31:0] saved_fault_pc,
    output reg [4:0] saved_fault_cause,
    output reg saved_fault_address_valid,
    output wire [7:0] saved_branch_invalidate,
    input wire restart_allowed,
    output wire [63:0] restart_address,
    input wire [31:0] user_program_words,
    input wire resume_approved,
    output wire resume_request,
    output wire [31:0] resume_epc,resume_tvec,
    output wire [1:0] resume_tstatus,
    output wire [10:0] resume_selector,
    output wire [1:0] global_request_valid,
    output wire [7:0] global_request_tags,
    output wire [127:0] global_request_addresses,
    output reg [11:0] global_request_opcodes,
    output reg [127:0] global_request_operands,global_request_expected,
    output wire [255:0] global_request_generations,global_request_sequences,
    input wire global_response_valid,global_response_error,global_response_written,
    input wire [3:0] global_response_tag,
    input wire [127:0] global_response_generation,
    input wire [63:0] global_response_value,
    output wire global_response_accept,
    input wire wait_timed,
    input wire [63:0] async_wait_cycles,dma_wait_cycles,fence_wait_cycles,
    output wire wait_prefetch,wait_publish,
    output wire [127:0] wait_sequence,
    output wire [5:0] wait_result_register,
    output wire [63:0] wait_result_value,
    output wire [3:0] external_fault_tag,
    output wire [127:0] external_fault_generation,
    output wire [15:0] global_irreversible,
    output wire dma_request,
    output reg dma_request_tag,
    output reg [63:0] dma_source,dma_destination,dma_rows,dma_row_bytes,dma_stride,
    output wire [63:0] dma_bytes,
    output wire [127:0] dma_generation,dma_request_sequence,dma_active_generation,
    input wire dma_ingress,dma_ingress_tag,dma_response,dma_response_tag,dma_response_error,
    input wire [127:0] dma_ingress_generation,dma_response_generation,
    input wire [63:0] dma_ingress_offset,
    input wire [255:0] dma_ingress_data,
    output wire dma_ingress_accept,dma_response_accept,
    output reg dma_put,
    input wire dma_progress,dma_progress_tag,
    input wire [127:0] dma_progress_generation,
    input wire [63:0] dma_progress_confirmed,dma_response_confirmed,
    output wire dma_progress_accept,dma_offer_valid,dma_offer_tag,
    output wire [127:0] dma_offer_generation,dma_confirmed,dma_confirmed_blocks,
    output wire [63:0] dma_offer_address,dma_offer_offset,
    output wire [5:0] dma_offer_bytes,dma_commit_bytes,
    output wire [255:0] dma_offer_data,
    output reg dma_list,
    input wire dma_list_ack,dma_list_ack_tag,
    input wire [127:0] dma_list_ack_generation,
    input wire [63:0] dma_list_ack_index,
    output wire dma_list_ack_accept,dma_list_offer_valid,dma_list_offer_tag,dma_list_offer_bad,
    output wire [127:0] dma_list_offer_generation,
    output wire [63:0] dma_list_offer_index,dma_list_offer_address,
    output reg dma_copy,
    output wire dma_copy_snapshot,dma_offer_copy,
    output wire [63:0] dma_offer_source,
    output wire dma_cache_fetch_valid,dma_cache_fetch_tag,
    output wire [127:0] dma_cache_fetch_generation,
    output wire [63:0] dma_cache_fetch_source,
    output wire [10:0] dma_cache_fetch_extent,
    output reg dma_ifetch,
    output wire ifetch_write,ifetch_publish,ifetch_tag,
    output wire [63:0] ifetch_source,ifetch_base,ifetch_size,ifetch_address,
    output wire [5:0] ifetch_bytes,
    output wire [255:0] ifetch_data,
    output reg [63:0] saved_fault_address,saved_fault_cycle,saved_ready_cycle,
    input wire bundle_valid,
    input wire bundle_fault,
    input wire trap_resume,
    input wire trap_register_write,
    input wire trap_branch_write,
    input wire trap_counter_write,output wire [63:0] debug_counter,debug_epilogue,
    output wire [5:0] debug_rotation,
    output wire counter_begin,output wire counted_taken,
    input wire [2:0] trap_branch_register,
    input wire [31:0] program_words,
    input wire prepared_ready,input wire prepared_token,
    output wire [63:0] transfer_address,output wire [2:0] transfer_register,
    output wire transfer_register_only,output wire transfer_candidate,
    output wire preparation_request,output wire [2:0] preparation_register,
    output wire [63:0] preparation_address,output reg [7:0] branch_invalidate,
    output wire accepted_issue,output wire cycle_advance,output wire accepted_halt,
    output wire accepted_call,
    input wire return_allowed,
    output wire [63:0] return_address,
    input wire [2:0] debug_branch_register,
    output wire [63:0] debug_branch_value,
    input wire [5:0] trap_register,
    input wire [63:0] trap_value,
    output reg [31:0] fault_pc,
    output reg [63:0] fault_cycle,
    output reg [4:0] fault_cause,
    output reg fault_address_valid,
    output reg [63:0] fault_address,
    input wire host_local_write,
    input wire [$clog2(LOCAL_BYTES/8)-1:0] host_local_address,
    input wire [63:0] host_local_data,
    input wire [63:0] cache_region_base,cache_region_bytes,
    input wire [$clog2(LOCAL_BYTES/8)-1:0] debug_local_address,
    output wire [63:0] debug_local_value,
    output wire debug_local_ready,
    output wire [31:0] preview_pc,
    output wire pipeline_busy,
    input wire [383:0] bundle_words,
    input wire [3:0] bundle_length,
    output wire issue_ready,
    output wire [31:0] pc,
    output reg [63:0] cycle,
    output reg halted, output reg fault,
    input wire [5:0] debug_register,
    output wire [63:0] debug_value,
    output wire debug_scalar_poison,debug_vector_poison,
    input wire [4:0] debug_vector_register,
    output wire [255:0] debug_vector_value
);
    `include "isa_constants.svh"
    localparam [8:0] OP_LD_LSH=15, OP_LD_LSH_U=16, OP_V1_LD_LSW_U=17, OP_LD_LSB=18, OP_ST_LSH=47;
    localparam [5:0] VLD=19, VST=20, VGATHER=21;
    localparam [8:0] OP_LD_SA=22;
    localparam [8:0] OP_STG=30,OP_AMO_ADD=31,OP_AMO_CAS=32,OP_AMO_SWAP=33;
    localparam [8:0] OP_DMA_GET=23,OP_DMA_GET2D=24,OP_DMA_PUT=25,OP_DMA_COPY=26,
        OP_DMA_GATHER=27,OP_DMA_SCATTER=28,OP_DMA_WAIT=29,OP_IFETCH=34;
    localparam [8:0] OP_SC_CFG=37,OP_SC_LDW=38,OP_SC_LDD=39,OP_SC_STW=40,OP_SC_STD=41,
        OP_SC_FILL=42,OP_SC_PIN=43,OP_SC_UNPIN=44,OP_SC_FLUSH=45,OP_SC_INV=46;
    localparam integer LOCAL_WORD_BITS=$clog2(LOCAL_BYTES/8);
    localparam [8:0] OP_CMP_NE=88, OP_CMP_LE=89, OP_CMP_GT=90, OP_CMP_GE=91,
        OP_CMP_LEU=92, OP_CMP_GTU=93, OP_CMP_GEU=94, OP_SHLI=95, OP_SHRI=96, OP_SRAI=97,
        OP_ROTI=98, OP_ROT=99, OP_ANDN=100, OP_MIN=101, OP_MAX=102, OP_MINU=103, OP_MAXU=104,
        OP_EXTR=105, OP_DEP=106, OP_SEL=107, OP_TBIT=108, OP_PAND=109, OP_POR=110, OP_PNOT=111;
    `include "v1_leb128.svh"
    localparam [8:0] OP_VARINT_LEN={3'd1,6'd50}, OP_VARINT_ELEN={3'd1,6'd51};
    localparam [5:0] CRC32C=0, HMIX=1, CLMUL=2, CLMULH=3, PEXT=4, PDEP=5,
                     VARINT_D=6, VARINT_E=7, AESENC=8, AESENCLAST=9, AESDEC=10,
                     AESDECLAST=11, SHA256R=12, SHA256MSG=13, VMATCHLEN=14;
    localparam [8:0] OP_MOV_SR=112, OP_MOV_RS=113, OP_LOOP_SET=267, OP_BR_CTOP=268, OP_TRAP=269, OP_ERET=270;
    `include "v1_profile_id.svh"
    reg [27:0] x_word;
    wire unused_x_word = &{1'b0,x_word};
    reg x_present;
    wire x_busy, parsing_fault, x_wb2, x_wb3, x_poison2, x_poison3;
    wire [5:0] x_wb2_rd, x_wb3_rd;
    wire [63:0] x_wb2_value;
    wire [5:0] x_wb3_value;
    wire issue_fire;
    wire fp_busy;
    wire [1:0] f_invalid, f_scalar_issue;
    wire [5:0] f_scalar_destination [0:1];
    wire x_scalar_issue;
    wire [5:0] x_scalar_destination;
    wire [4:0] f_write_valid [0:1], f_write_vector [0:1], f_write_poison [0:1];
    wire [29:0] f_write_register [0:1];
    wire [1279:0] f_write_data [0:1];
    reg [1:0] vector_memory, memory_gather, memory_post_write;
    reg [1:0] buffered_store, epoch_control, commit_control;
    reg [1:0] act_load, act_check;
    wire [1:0] act_record, act_retained, act_exhausted;
    reg [1:0] load_retained, retained_poison;
    reg [63:0] retained_data [0:1];
    wire [63:0] act_valid;
    wire [64*LOCAL_WORD_BITS-1:0] act_addresses;
    wire [127:0] act_generation;
    reg [63:0] act_remove;
    wire ssb_busy, ssb_publishing, commit_write;
    wire [4:0] ssb_count;
    wire [16*LOCAL_WORD_BITS-1:0] ssb_addresses;
    wire [1023:0] ssb_data;
    wire [LOCAL_WORD_BITS-1:0] commit_address;
    wire [63:0] commit_data;
    wire async_quiet;
    wire dma_quiet,dma_publish;
    wire quiet=!pipeline_busy && (handler_active || ssb_count==0) && async_quiet &&
        dma_quiet;
    wire gather_busy, gather_overlap;
    wire [1:0] gather_fault;
    wire [63:0] gather_bad_address [0:1];
    reg [63:0] memory_post_value [0:1];
    reg [5:0] memory_post_rd [0:1];
    reg [27:0] memory_desc [0:1], memory_displacement [0:1];
    integer memory_exts [0:1];
    reg [63:0] address_offset, post_delta;
    reg [27:0] f_word [0:1], f_desc [0:1];
    reg [1:0] f_present, f_has_extension;
    integer f_slots;
    wire [63:0] memory_raw [0:1];
    reg [63:0] r [0:63];
    reg [63:0] scalar_poison;
    reg [15:0] predicates;
    wire [63:0] issue_scalar [0:63];
    wire [63:0] issue_scalar_poison;
    wire [15:0] issue_predicates;
    reg cache_configure,cache_config_poison;
    reg [63:0] cache_config_base,cache_config_word;
    reg [1:0] cache_memory,cache_probe_active,cache_probe_dword;
    reg [1:0] cache_probe_address_poison,cache_probe_store_poison,cache_probe_tags;
    reg [5:0] cache_probe_kind;
    reg [7:0] cache_probe_predicate;
    wire cache_config_accepted,cache_pending;
    wire [4:0] cache_config_cause;
    wire [63:0] cache_active_base;
    wire [21:0] cache_active_bytes;
    wire [9:0] cache_probe_causes;
    wire [1:0] cache_probe_address_valid,cache_read,cache_predicate_write,cache_scalar_write,cache_retire_store,cache_retire_miss;
    wire [127:0] cache_probe_fault_addresses,cache_read_addresses,cache_retire_addresses,cache_retire_values;
    wire [11:0] cache_retire_scalar;
    wire [7:0] cache_retire_predicate,cache_retire_store_bytes;
    wire [1:0] cache_transfer_ready,cache_consume;
    wire cache_fill_install,cache_writeback_clear;
    wire [10:0] cache_fill_set,cache_writeback_entry,cache_scan_entry;
    wire [1:0] cache_fill_way;
    wire [63:0] cache_fill_backing;
    wire [1:0] cache_transfer_request,cache_transfer_issue;
    wire cache_command=V1_CACHE && (|cache_transfer_request);
    wire cache_lane=!cache_transfer_request[0] && cache_transfer_request[1];
    wire cache_command_tag=cache_probe_tags[cache_lane];
    wire [1:0] cache_command_kind;
    wire [3:0] cache_command_line_shift;
    wire [10:0] cache_command_victim,cache_command_set;
    wire [1:0] cache_command_way;
    wire cache_command_dirty;
    wire [63:0] cache_command_source,cache_command_destination,cache_command_lease_base,cache_command_lease_bytes;
    wire [63:0] cache_command_old_backing,cache_scan_backing;
    wire [2047:0] cache_dirty_entries;
    reg [31:0] instruction_pc,waiting_pc;
    reg [1:0] async_submit,async_data_fault,async_poison_fault;
    reg [7:0] async_tags;
    reg wait_operation,wait_fence;
    reg [3:0] wait_tag;
    reg [5:0] wait_destination;
    reg [1:0] dma_prepare;
    reg dma_wait_tag;
    wire dma_waiting,dma_wait_error,dma_wait_deadline,dma_command_ready,dma_bad_address,dma_bad_size;
    wire dma_wait_admissible,dma_active_wait_tag;
    wire [1:0] dma_lease_valid,dma_lease_writes;
    wire [127:0] dma_lease_bases,dma_lease_sizes;
    wire [63:0] dma_local_base=dma_put && !dma_list ? dma_source : dma_destination;
    wire [1:0] dma_list_leases;
    wire [127:0] dma_list_bases,dma_list_sizes;
    wire dma_list_bad,dma_list_conflict;
    wire [63:0] dma_list_bytes,dma_list_fault_address;
    wire [63:0] dma_fault_address,dma_service_base,dma_service_address;
    wire dma_service_valid;
    wire [5:0] dma_service_bytes;
    wire [255:0] dma_service_data;
    wire [511:0] dma_write_address,dma_write_data;
    wire [63:0] dma_write_mask;
    wire dma_read_next,dma_read_ready;
    wire [63:0] dma_read_address;
    wire [5:0] dma_read_bytes;
    wire [7:0] dma_read_words;
    wire [$clog2(LOCAL_BYTES/32)-1:0] dma_read_low,dma_read_high;
    wire [511:0] dma_read_word_data;
    wire [255:0] dma_payload_data;
    wire dma_slot_ready,dma_slot_bad;
    wire dma_service_cache,dma_cache_publish,dma_cache_clear;
    wire [10:0] dma_cache_publish_entry,dma_cache_read_entry;
    wire dma_cache_read_valid,dma_cache_read_ready;
    wire [63:0] dma_cache_read_address,dma_cache_read_backing;
    wire [9:0] dma_cache_read_offset;
    wire dma_cache_read_next_valid,dma_cache_read_next_tag;
    wire [127:0] dma_cache_read_next_generation;
    wire [10:0] dma_cache_read_next_entry;
    wire [63:0] dma_cache_read_next_address;
    wire [9:0] dma_cache_read_next_offset;
    wire dma_read_captured_cache;
    wire dma_list_read_next,dma_list_read_ready;
    wire [63:0] dma_list_read_address,dma_list_read_data;
    wire [7:0] dma_list_read_words;
    wire [$clog2(LOCAL_BYTES/32)-1:0] dma_list_read_low,dma_list_read_high;
    wire [511:0] dma_list_word_data;
    wire dma_copy_bad_size,dma_copy_bad_address;
    wire [63:0] dma_copy_fault_address;
    wire ifetch_bad_size,ifetch_bad_address,ifetch_occupied,slot_stage_conflict,dma_service_stage;
    wire [63:0] ifetch_fault_address,dma_service_source,dma_service_extent;
    wire [1:0] async_conflict;
    wire wait_admissible,async_waiting,wait_success,wait_failure,wait_deadline;
    wire deadline_fault=wait_deadline || dma_wait_deadline;
    wire wait_fault=wait_failure || deadline_fault || dma_wait_error;
    wire waiting=async_waiting || dma_waiting;
    wire [127:0] global_wait_sequence,global_failed_generation;
    wire [3:0] global_failed_tag;
    assign external_fault_tag=V1_DMA ? {3'b0,dma_active_wait_tag} : global_failed_tag;
    assign external_fault_generation=V1_DMA ? dma_active_generation : global_failed_generation;
    assign wait_publish=(wait_success || dma_publish) && !fault && !halted;
    assign pc=waiting && !wait_publish ? waiting_pc : instruction_pc;
    wire dma_allocate=(issue_fire && (|dma_prepare)) || (|cache_transfer_issue);
    assign dma_request=dma_allocate && !cache_command && dma_bytes!=0;
    for(genvar scalar=0;scalar<64;scalar=scalar+1)begin:publication_bypass
        wire first_cache=cache_scalar_write[0] && cache_retire_scalar[5:0]==6'(scalar);
        wire second_cache=cache_scalar_write[1] && cache_retire_scalar[11:6]==6'(scalar);
        assign issue_scalar[scalar]=second_cache ? cache_retire_values[127:64] :
            first_cache ? cache_retire_values[63:0] :
            scalar!=0 && wait_publish && wait_result_register==6'(scalar) ? wait_result_value : r[scalar];
        assign issue_scalar_poison[scalar]=!(first_cache || second_cache) && scalar_poison[scalar];
    end
    for(genvar predicate=0;predicate<16;predicate=predicate+1)begin:cache_predicate_bypass
        assign issue_predicates[predicate]=cache_predicate_write[1] && cache_retire_predicate[7:4]==4'(predicate) ?
            cache_retire_miss[1] : cache_predicate_write[0] && cache_retire_predicate[3:0]==4'(predicate) ?
            cache_retire_miss[0] : predicates[predicate];
    end
    assign global_request_valid=async_submit & {2{issue_fire}};
    assign global_request_tags=async_tags;
    generate if(V1_ASYNC)begin:async_memory
        strata_async_port requests(
            .clk(clk),.reset(reset),.submit(async_submit),.submit_tags(async_tags),.issue(issue_fire),
            .submit_opcodes(global_request_opcodes),
            .allocation_conflict(async_conflict),.submit_generations(global_request_generations),
            .submit_sequences(global_request_sequences),.response_valid(global_response_valid),
            .response_tag(global_response_tag),.response_generation(global_response_generation),
            .response_error(global_response_error),.response_written(global_response_written),
            .response_value(global_response_value),
            .response_accept(global_response_accept),.wait_start(wait_prefetch),.wait_fence(wait_fence),
            .wait_timed(wait_timed),.wait_budget(wait_fence ? fence_wait_cycles : async_wait_cycles),
            .wait_advance(!fault && !halted),
            .wait_tag(wait_tag),.wait_destination(wait_destination),.wait_admissible(wait_admissible),
            .waiting(async_waiting),.wait_success(wait_success),.wait_failure(wait_failure),.wait_deadline(wait_deadline),
            .result_destination(wait_result_register),.result_value(wait_result_value),
            .wait_sequence(global_wait_sequence),.failed_tag(global_failed_tag),
            .failed_generation(global_failed_generation),.irreversible(global_irreversible),.quiet(async_quiet)
        );
    end else begin:no_async_memory
        assign async_conflict=0;
        assign global_request_generations=0;assign global_request_sequences=0;
        assign global_response_accept=0;
        assign wait_admissible=V1_DMA && dma_wait_admissible && (!wait_timed || dma_wait_cycles!=0);
        assign async_waiting=0;assign wait_success=0;assign wait_failure=0;assign wait_deadline=0;
        assign wait_result_register=0;assign wait_result_value=0;assign global_wait_sequence=0;
        assign global_failed_tag=0;assign global_failed_generation=0;
        assign global_irreversible=0;
        assign async_quiet=1;
        wire unused_async = &{1'b0,global_response_valid,global_response_tag,global_response_generation,
            global_response_error,global_response_written,global_response_value,wait_fence,wait_tag,wait_destination,
            wait_timed,async_wait_cycles,fence_wait_cycles};
    end endgenerate
    generate if(V1_DMA_LIST)begin:list_ranges
        strata_dma_list_geometry #(.LOCAL_BYTES(LOCAL_BYTES)) geometry(
            .list_base(dma_source),.count(dma_rows),.payload_base(dma_local_base),
            .payload_bytes(dma_list ? dma_bytes : 64'b0),.payload_write(!dma_put),
            .list_bytes(dma_list_bytes),.bad(dma_list_bad),.conflict(dma_list_conflict),
            .bad_address(dma_list_fault_address)
        );
        wire [255:64] unused_padded_data;
        strata_dma_read_window #(.LOCAL_BYTES(LOCAL_BYTES)) descriptor_read(
            .clk(clk),.reset(reset),.read(dma_list_read_next),
            .address(dma_list_read_address[$clog2(LOCAL_BYTES)-1:0]),.count(6'd8),
            .low_row(dma_list_read_low),.high_row(dma_list_read_high),
            .read_words(dma_list_read_words),.word_data(dma_list_word_data),
            .ready(dma_list_read_ready),.data({unused_padded_data,dma_list_read_data})
        );
        wire unused_address_bits = &{1'b0,dma_list_read_address[63:$clog2(LOCAL_BYTES)]};
    end else begin:no_list_ranges
        assign dma_list_bytes=0;assign dma_list_bad=0;assign dma_list_conflict=0;assign dma_list_fault_address=0;
        assign dma_list_read_ready=0;assign dma_list_read_data=0;
        assign dma_list_read_words=0;assign dma_list_read_low=0;assign dma_list_read_high=0;
        wire unused_list_read = &{1'b0,dma_list_read_next,dma_list_read_address,dma_list_word_data,
            dma_list_read_words,dma_list_read_low,dma_list_read_high};
    end endgenerate
    generate if(V1_DMA_COPY)begin:global_copy
        wire snapshot;
        strata_dma_copy_geometry geometry(
            .source(dma_source),.destination(dma_destination),.bytes(dma_row_bytes),
            .bad_size(dma_copy_bad_size),.bad_address(dma_copy_bad_address),
            .snapshot(snapshot),.fault_address(dma_copy_fault_address)
        );
        assign dma_copy_snapshot=dma_copy && snapshot;
    end else begin:no_global_copy
        assign dma_copy_bad_size=0;assign dma_copy_bad_address=0;
        assign dma_copy_fault_address=0;assign dma_copy_snapshot=0;
    end endgenerate
    generate if(V1_IFETCH)begin:instruction_staging
        strata_ifetch_geometry #(.CODE_WORDS(CODE_WORDS)) geometry(
            .source(dma_source),.destination(dma_destination),.bytes(dma_row_bytes),
            .occupied_end_words(program_words),.bad_size(ifetch_bad_size),
            .bad_address(ifetch_bad_address),.occupied(ifetch_occupied),.fault_address(ifetch_fault_address)
        );
    end else begin:no_instruction_staging
        assign ifetch_bad_size=0;assign ifetch_bad_address=0;
        assign ifetch_occupied=0;assign ifetch_fault_address=0;
    end endgenerate
    assign ifetch_write=dma_service_stage && dma_service_valid && !fault && !halted;
    assign ifetch_publish=dma_service_stage && wait_publish && dma_service_extent!=0;
    assign ifetch_tag=dma_service_stage && dma_active_wait_tag;
    assign ifetch_source=dma_service_stage ? dma_service_source : 0;
    assign ifetch_base=dma_service_stage ? dma_service_base : 0;
    assign ifetch_size=dma_service_stage ? dma_service_extent : 0;
    assign ifetch_address=ifetch_write ? dma_service_address : 0;
    assign ifetch_bytes=ifetch_write ? dma_service_bytes : 0;
    assign ifetch_data=ifetch_write ? dma_service_data : 0;
    generate if(V1_DMA)begin:dma_inbound
        reg [127:0] sequence_cursor;
        always @(posedge clk)
            if(reset)sequence_cursor<=0;
            else if(wait_prefetch)sequence_cursor<=sequence_cursor+128'd1;
        assign wait_sequence=sequence_cursor;
        wire unused_global_wait_sequence = &{1'b0,global_wait_sequence};
        wire geometry_bad,geometry_bad_size;
        wire [63:0] slot_bad_address,geometry_bad_address,geometry_bytes;
        assign dma_command_ready=dma_slot_ready && !dma_list_conflict && !(dma_ifetch && ifetch_occupied);
        assign dma_bytes=(dma_copy || dma_ifetch) ? dma_row_bytes : geometry_bytes;
        assign dma_bad_size=dma_ifetch ? ifetch_bad_size : dma_copy ? dma_copy_bad_size : geometry_bad_size;
        assign dma_bad_address=(!cache_command && dma_slot_bad) ||
            (dma_ifetch ? ifetch_bad_address : dma_copy ? dma_copy_bad_address : dma_list ? dma_list_bad : geometry_bad);
        assign dma_fault_address=dma_ifetch ? (ifetch_bad_address || ifetch_bad_size ? ifetch_fault_address : dma_destination) :
            dma_copy ? dma_copy_fault_address : dma_list ? dma_list_fault_address :
            (geometry_bad && !(dma_put && dma_slot_bad) ? geometry_bad_address : slot_bad_address);
        strata_dma_geometry #(.LOCAL_BYTES(LOCAL_BYTES)) geometry(
            .source(dma_put ? dma_destination : dma_source),.destination(dma_local_base),
            .rows(dma_rows),.row_bytes(dma_row_bytes),
            .stride(dma_stride),.total(geometry_bytes),.bad_size(geometry_bad_size),.bad_address(geometry_bad),
            .fault_address(geometry_bad_address)
        );
        wire slot_tag=cache_command ? cache_command_tag : dma_request_tag;
        wire [63:0] slot_source=cache_command ? cache_command_source : dma_source;
        wire [63:0] slot_destination=cache_command ? cache_command_destination : dma_destination;
        if(V1_CACHE)begin:slots
            wire unused_cache_fabric,unused_cache_offer;
            strata_dma_cache_tags #(.LOCAL_BYTES(LOCAL_BYTES),.ALLOW_OUTBOUND(V1_DMA_PUT),.ALLOW_LIST(V1_DMA_LIST),
                .STAGE_BYTES(V1_IFETCH ? 4*CODE_WORDS : 0)) transfer(
                `include "rtl/strata_fetched_dma_connections.svh"
                ,
                .command_cache(cache_command),.cache_kind(cache_command_kind),.cache_line_shift(cache_command_line_shift),
                .cache_victim_entry(cache_command_victim),.cache_victim_dirty(cache_command_dirty),
                .cache_victim_backing(cache_command_old_backing),.cache_lease_base(cache_command_lease_base),
                .cache_lease_bytes(cache_command_lease_bytes),.cache_dirty_entries(cache_dirty_entries),
                .cache_requires_fabric(unused_cache_fabric),.cache_read_ready(dma_cache_read_ready),
                .cache_read_backing(dma_cache_read_backing),.cache_read_valid(dma_cache_read_valid),
                .offer_cache(unused_cache_offer),.cache_read_entry(dma_cache_read_entry),
                .cache_read_address(dma_cache_read_address),.cache_read_offset(dma_cache_read_offset),
                .cache_read_next_valid(dma_cache_read_next_valid),.cache_read_next_tag(dma_cache_read_next_tag),
                .cache_read_next_generation(dma_cache_read_next_generation),.cache_read_next_entry(dma_cache_read_next_entry),
                .cache_read_next_address(dma_cache_read_next_address),.cache_read_next_offset(dma_cache_read_next_offset),
                .cache_fetch_valid(dma_cache_fetch_valid),.cache_fetch_source(dma_cache_fetch_source),
                .cache_fetch_extent(dma_cache_fetch_extent),.cache_clear_dirty(dma_cache_clear),
                .service_cache(dma_service_cache),.cache_publish(dma_cache_publish),.cache_publish_entry(dma_cache_publish_entry)
            );
        end else begin:slots
            strata_dma_two_tags #(.LOCAL_BYTES(LOCAL_BYTES),.ALLOW_OUTBOUND(V1_DMA_PUT),.ALLOW_LIST(V1_DMA_LIST),
                .STAGE_BYTES(V1_IFETCH ? 4*CODE_WORDS : 0)) transfer(
                `include "rtl/strata_fetched_dma_connections.svh"
            );
        end
        strata_dma_service_split split(
            .valid(dma_service_valid && !dma_service_stage),.address(dma_service_address),
            .count(dma_service_bytes),.data(dma_service_data),
            .write_address(dma_write_address),.write_data(dma_write_data),.write_mask(dma_write_mask)
        );
    end else begin:no_dma
        assign dma_slot_ready=0;assign dma_slot_bad=0;
        assign dma_generation=0;assign dma_request_sequence=0;assign dma_active_generation=0;
        assign dma_quiet=1;assign dma_wait_admissible=0;assign dma_active_wait_tag=0;assign dma_publish=0;
        assign dma_ingress_accept=0;assign dma_response_accept=0;
        assign dma_waiting=0;assign dma_wait_error=0;assign dma_wait_deadline=0;assign dma_command_ready=0;assign dma_bad_address=0;
        assign dma_bytes=0;assign dma_bad_size=0;
        assign dma_lease_valid=0;assign dma_fault_address=0;assign dma_lease_bases=0;assign dma_lease_sizes=0;
        assign dma_lease_writes=0;
        assign dma_list_leases=0;assign dma_list_bases=0;assign dma_list_sizes=0;
        assign dma_list_read_next=0;assign dma_list_read_address=0;assign dma_list_ack_accept=0;
        assign dma_list_offer_valid=0;assign dma_list_offer_tag=0;assign dma_list_offer_bad=0;
        assign dma_list_offer_generation=0;assign dma_list_offer_index=0;assign dma_list_offer_address=0;
        assign dma_progress_accept=0;assign dma_confirmed=0;
        assign dma_confirmed_blocks=0;
        assign dma_read_next=0;assign dma_read_address=0;assign dma_read_bytes=0;
        assign dma_offer_valid=0;assign dma_offer_tag=0;assign dma_offer_address=0;assign dma_offer_offset=0;
        assign dma_offer_generation=0;assign dma_offer_bytes=0;assign dma_commit_bytes=0;
        assign dma_offer_copy=0;assign dma_offer_source=0;
        assign dma_service_base=0;assign dma_service_address=0;
        assign dma_service_valid=0;assign dma_service_bytes=0;assign dma_service_data=0;
        assign dma_service_stage=0;assign dma_service_source=0;assign dma_service_extent=0;assign slot_stage_conflict=0;
        assign dma_write_address=0;assign dma_write_data=0;assign dma_write_mask=0;
        assign wait_sequence=global_wait_sequence;
        wire unused_dma = &{1'b0,dma_ingress,dma_ingress_tag,dma_response,dma_response_tag,dma_response_error,
            dma_ingress_generation,dma_response_generation,dma_ingress_offset,dma_ingress_data,dma_wait_cycles,
            dma_wait_tag,dma_wait_admissible,dma_service_base,dma_service_address,dma_service_valid,dma_service_bytes,
            dma_service_data,dma_write_address,dma_write_data,dma_write_mask,
            dma_progress,dma_progress_tag,dma_progress_generation,dma_progress_confirmed,
            dma_response_confirmed,dma_read_ready,dma_read_captured_cache,dma_slot_ready,dma_slot_bad,
            cache_command_tag,cache_command_source,cache_command_destination,
            dma_list_bad,dma_list_conflict,dma_list_fault_address,dma_list_bytes,
            dma_list_read_ready,dma_list_read_data,dma_list_ack,dma_list_ack_tag,dma_list_ack_generation,dma_list_ack_index,
            dma_copy_bad_size,dma_copy_bad_address,dma_copy_fault_address,
            ifetch_bad_size,ifetch_bad_address,ifetch_fault_address};
    end endgenerate
    assign dma_offer_data=dma_offer_copy ? 256'b0 : dma_payload_data;
    assign dma_cache_fetch_tag=dma_cache_fetch_valid && dma_offer_tag;
    assign dma_cache_fetch_generation=dma_cache_fetch_valid ? dma_offer_generation : 0;
    generate if(V1_DMA_PUT)begin:outbound_read
        wire [63:0] next_address=dma_cache_read_next_valid ? dma_cache_read_next_address : dma_read_address;
        strata_dma_read_window #(.LOCAL_BYTES(LOCAL_BYTES)) read_window(
            .clk(clk),.reset(reset),.read(dma_read_next || dma_cache_read_next_valid),
            .address(next_address[$clog2(LOCAL_BYTES)-1:0]),
            .count(dma_cache_read_next_valid ? 6'd32 : dma_read_bytes),.low_row(dma_read_low),.high_row(dma_read_high),
            .read_words(dma_read_words),.word_data(dma_read_word_data),.ready(dma_read_ready),
            .data(dma_payload_data)
        );
        wire unused_address_bits = &{1'b0,next_address[63:$clog2(LOCAL_BYTES)]};
    end else begin:no_outbound_read
        assign dma_read_ready=0;assign dma_payload_data=0;
        assign dma_read_low=0;assign dma_read_high=0;assign dma_read_words=0;
        wire unused_read = &{1'b0,dma_read_next,dma_read_address,dma_read_bytes,
            dma_read_low,dma_read_high,dma_read_words,dma_read_word_data,
            dma_cache_read_next_valid,dma_cache_read_next_address};
    end endgenerate
    reg [63:0] suspended_scalar [0:63];
    reg [63:0] suspended_scalar_poison;
    reg [63:0] suspended_branch [0:7];
    reg [63:0] suspended_lc,suspended_ec;
    reg [5:0] suspended_rrb;
    reg [15:0] suspended_predicates;
    wire read_suspended=V1_HANDLER && handler_active && debug_suspended;
    reg [31:0] tvec,tvec_value;
    reg tvec_write;
    reg [9:0] repair_selector;
    reg repair_selected;
    reg select_write,window_data_write,window_poison_write,epc_write,status_write;
    reg [31:0] saved_epc;
    reg [1:0] saved_tstatus;
    reg returning;
    reg [63:0] window_value;
    wire [1:0] saved_bank=repair_selector[7:6];
    wire [5:0] saved_index=repair_selector[5:0];
    wire [63:0] saved_vector_word;
    wire saved_vector_taint;
    wire repair_issue=V1_REPAIR && issue_fire && (window_data_write || window_poison_write);

    function automatic valid_selector(input [63:0] bits);
        case(bits[7:6])
            0:valid_selector=bits[63:8]==0;
            1:valid_selector=bits[63:10]==0 && !bits[5];
            2:valid_selector=bits[63:8]==0 && bits[5:4]==0;
            default:valid_selector=bits[63:8]==0 && bits[5:0]<=10;
        endcase
    endfunction

    assign saved_branch_invalidate=repair_issue && window_data_write && saved_bank==3 &&
        saved_index<8 ? (8'b1<<saved_index[2:0]) : 8'b0;
    wire [31:0] vector_poison;
    wire debug_vector_poison_select;
    reg [63:0] breg [0:7];
    reg [63:0] lc,counter_value,ec,epilogue_value,issue_count;
    reg [5:0] rrb,rotation_value;
    reg counter_write,epilogue_write,rotation_write,special_lc_write;

    function automatic [5:0] physical_scalar(input [5:0] index, input [4:0] bias);
        physical_scalar=index[5] ? {1'b1,index[4:0]+bias} : index;
    endfunction

    function automatic [4:0] physical_vector(input [4:0] index, input [3:0] bias);
        physical_vector=index[4] ? {1'b1,index[3:0]+bias} : index;
    endfunction

    function automatic [3:0] physical_predicate(input [3:0] index, input [2:0] bias);
        physical_predicate=index[3] ? {1'b1,index[2:0]+bias} : index;
    endfunction
    reg [1:0] bwrite_en;
    reg call_write;
    reg [31:0] memory_word [0:1];
    integer memory_lanes;
    reg [63:0] memory_address [0:1];
    assign global_request_addresses=V1_ASYNC ? {memory_address[1],memory_address[0]} : 128'b0;
    reg [63:0] memory_store_data [0:1];
    reg [5:0] memory_width [0:1];
    reg [5:0] memory_destination [0:1];
    reg [1:0] memory_load, memory_store, memory_active, memory_unsigned;
    wire [1:0] active_appends=buffered_store & memory_active;
    wire [1:0] active_controls=epoch_control & memory_active;
    reg [1:0] load_unsigned, load_suppressed, load_poison_writeback;
    reg [1:0] memory_poison_fault, memory_data_fault, suppressed_load;
    reg [1:0] integer_poison_fault, lane_poison;
    reg memory_overlap;
    reg [2:0] latency [0:1];
    reg [127:0] product;
    // Different operation latencies use distinct writeback paths; variable-depth
    // pipelines must never overwrite a value from an earlier issue.
    reg [1:0] load_valid [0:1];
    reg [5:0] load_rd [0:1][0:1];
    reg [63:0] load_data [0:1];
    reg [63:0] load_raw [0:1];
    reg [5:0] load_width [0:1];
    reg [2:0] load_offset [0:1];
    wire [63:0] load_shifted [0:1];
    wire [63:0] load_converted [0:1];
    genvar convert;
    generate for(convert=0;convert<2;convert=convert+1)begin:load_conversion
        assign load_shifted[convert]=load_raw[convert] >> (load_offset[convert]*8);
        assign load_converted[convert]=load_width[convert]==1?
            {{56{load_shifted[convert][7] && !load_unsigned[convert]}},load_shifted[convert][7:0]}:
            load_width[convert]==2?
            {{48{load_shifted[convert][15] && !load_unsigned[convert]}},load_shifted[convert][15:0]}:
            load_width[convert]==4?{{32{load_shifted[convert][31] && !load_unsigned[convert]}},load_shifted[convert][31:0]}:load_shifted[convert];
    end endgenerate
    reg [1:0] middle_valid, middle_poison;
    reg [5:0] middle_rd [0:1];
    reg [63:0] middle_data [0:1];
    reg [1:0] low_valid [0:1], low_poison [0:1];
    reg [5:0] low_rd [0:1][0:1];
    reg [63:0] low_data [0:1][0:1];
    reg [2:0] high_valid [0:1], high_poison [0:1];
    reg [5:0] high_rd [0:1][0:2];
    reg [63:0] high_data [0:1][0:2];
    reg [63:0] bubble_count;
    reg [31:0] lane_word [0:1];
    integer lane_extensions [0:1];
    reg [63:0] lane_immediate [0:1];
    reg [27:0] lane_descriptor [0:1];
    reg [31:0] branch_word;
    reg [63:0] branch_immediate;
    reg branch_valid;
    reg [63:0] values [0:1];
    reg [5:0] destinations [0:1];
    reg [1:0] write_en;
    reg [15:0] next_predicates, predicate_write_mask, predicate_force_clear;
    reg [31:0] next_pc;
    reg [63:0] duration;
    reg stop_halt, decode_fault, fetch_fault, resource_fault, control_poison_fault, explicit_trap;
    reg [63:0] fetch_bad_address;
    reg [1:0] illegal_csr,privileged_csr;
    wire structural_fault=decode_fault || (|f_invalid);
    generate if(V1_CACHE)begin:software_cache
        wire candidate_enabled,cache_quiet,any_dirty,any_pinned;
        wire [21:0] candidate_bytes;
        wire [3:0] cache_line_shift,cache_set_shift;
        wire [2:0] cache_ways;
        wire cache_lru;
        wire [11:0] cache_entries;
        wire [21:0] sets,global_bytes,victim_entries;
        wire [127:0] global_starts,lease_bases,victim_local,victim_backing;
        wire [43:0] lease_bytes;
        wire [7:0] regions;
        wire [1:0] lease_write,hits,victim_resident,victim_dirty,retire;
        wire [3:0] victim_ways,heads;
        wire [15:0] ranks;
        wire [2:0] scan_flags;
        wire owns_config=cache_config_base==cache_region_base && cache_region_bytes!=0 &&
            64'(candidate_bytes)<=cache_region_bytes &&
            {1'b0,cache_region_base}+{1'b0,cache_region_bytes}<=65'(LOCAL_BYTES);
        strata_sc_lookup #(.LOCAL_BYTES(LOCAL_BYTES)) cache(
            // Include the last drain boundary even when its fixed writes are
            // visible at the current cycle and there is no future work.
            .clk(clk),.reset(reset),.advance(bundle_valid && !halted),.accept_bundle(issue_fire),
            .configure(cache_configure),.config_standalone(bundle_length==1),
            .config_poison(cache_config_poison),.core_quiet(quiet),.config_owned(owns_config),
            .config_base(cache_config_base),.config_word(cache_config_word),
            .config_candidate_enabled(candidate_enabled),.config_accepted(cache_config_accepted),
            .config_candidate_bytes(candidate_bytes),.config_cause(cache_config_cause),
            .active_base(cache_active_base),.active_line_shift(cache_line_shift),.active_set_shift(cache_set_shift),
            .active_ways(cache_ways),.active_lru(cache_lru),.active_entries(cache_entries),.active_bytes(cache_active_bytes),
            .quiet(cache_quiet),.pending(cache_pending),.any_dirty(any_dirty),.any_pinned(any_pinned),
            .probe_active(cache_probe_active),.probe_dword(cache_probe_dword),
            .probe_address_poison(cache_probe_address_poison),.probe_store_poison(cache_probe_store_poison),
            .probe_epoch_permitted({2{!ssb_busy && (ssb_count==0 || handler_active)}}),.probe_kind(cache_probe_kind),
            .probe_addresses({memory_address[1],memory_address[0]}),
            .probe_store_data({memory_store_data[1],memory_store_data[0]}),
            .probe_scalar({memory_destination[1],memory_destination[0]}),.probe_predicate(cache_probe_predicate),
            .probe_tags(cache_probe_tags),.probe_local_causes(10'b0),.probe_remote_causes({5'd7,5'd7}),
            .probe_causes(cache_probe_causes),.probe_address_valid(cache_probe_address_valid),
            .probe_fault_addresses(cache_probe_fault_addresses),.probe_sets(sets),.probe_global_bytes(global_bytes),
            .probe_global_starts(global_starts),.probe_lease_bases(lease_bases),.probe_lease_bytes(lease_bytes),
            .probe_lease_write(lease_write),.probe_regions(regions),.probe_hits(hits),
            .probe_victim_resident(victim_resident),.probe_victim_dirty(victim_dirty),
            .probe_victim_ways(victim_ways),.probe_victim_entries(victim_entries),
            .probe_victim_local(victim_local),.probe_victim_backing(victim_backing),
            .probe_ranks(ranks),.probe_heads(heads),.transfer_ready(cache_transfer_ready),
            .transfer_issue(cache_transfer_issue),.consume(cache_consume),
            .fill_install(cache_fill_install),.fill_set(cache_fill_set),.fill_way(cache_fill_way),
            .fill_backing(cache_fill_backing),.writeback_clear(cache_writeback_clear),
            .writeback_entry(cache_writeback_entry),.scan_entry(cache_scan_entry),
            .scan_backing(cache_scan_backing),.scan_flags(scan_flags),.dirty_entries(cache_dirty_entries),
            .local_read(cache_read),.local_read_address(cache_read_addresses),.local_read_word({memory_raw[1],memory_raw[0]}),
            .retire(retire),.retire_miss(cache_retire_miss),.retire_scalar_write(cache_scalar_write),
            .retire_predicate_write(cache_predicate_write),.retire_store(cache_retire_store),
            .retire_scalar(cache_retire_scalar),.retire_predicate(cache_retire_predicate),
            .retire_store_bytes(cache_retire_store_bytes),.retire_address(cache_retire_addresses),.retire_value(cache_retire_values)
        );
        for(genvar lane=0;lane<2;lane=lane+1)begin:commands
            wire [2:0] kind=cache_probe_kind[lane*3 +:3];
            assign cache_transfer_request[lane]=cache_probe_active[lane] && (kind==3'd2 || kind==3'd3);
        end
        // Propose geometry before acceptance. Neither tag allocation nor a
        // set reservation can survive another slot fault in this bundle.
        assign cache_transfer_ready={2{dma_slot_ready && !dma_slot_bad &&
            !(|dma_prepare) && !(&cache_transfer_request)}};
        assign cache_command_kind=cache_probe_kind[cache_lane*3 +:3]==3'd3 ? 2'd2 :
            hits[cache_lane] ? 2'd0 : 2'd1;
        assign cache_command_line_shift=cache_line_shift;
        assign cache_command_source=cache_command_kind==2'd2 ? 0 : global_starts[cache_lane*64 +:64];
        assign cache_command_destination=cache_command_kind==2'd2 ? cache_active_base : victim_local[cache_lane*64 +:64];
        assign cache_command_set=sets[cache_lane*11 +:11];
        assign cache_command_way=victim_ways[cache_lane*2 +:2];
        assign cache_command_victim=victim_entries[cache_lane*11 +:11];
        assign cache_command_dirty=cache_command_kind==2'd1 && victim_dirty[cache_lane];
        assign cache_command_old_backing=victim_backing[cache_lane*64 +:64];
        assign cache_command_lease_base=lease_bases[cache_lane*64 +:64];
        assign cache_command_lease_bytes=64'(lease_bytes[cache_lane*22 +:22]);

        reg [12:0] fill_location[0:1];
        always @(posedge clk)begin
            if(reset)begin fill_location[0]<=0;fill_location[1]<=0;end
            else if((|cache_transfer_issue) && cache_command_kind==2'd1)
                fill_location[cache_command_tag]<={cache_command_set,cache_command_way};
        end
        assign cache_consume=wait_publish ? (2'b01<<dma_active_wait_tag) : 2'b0;
        assign cache_fill_install=dma_cache_publish && wait_publish;
        assign {cache_fill_set,cache_fill_way}=fill_location[dma_active_wait_tag];
        assign cache_fill_backing=dma_service_source;
        assign cache_writeback_clear=dma_cache_clear;
        assign cache_writeback_entry=dma_cache_read_entry;
        assign cache_scan_entry=dma_cache_read_next_entry;

        // Capture the selected fabric head and directory backing with the
        // synchronous SRAM address. Forwarded dirty bits do not grant reads.
        reg read_valid,read_tag;
        reg [127:0] read_generation;
        reg [10:0] read_entry;
        reg [9:0] read_offset;
        reg [63:0] read_address,read_backing;
        always @(posedge clk)begin
            if(reset)read_valid<=0;
            else begin
                read_valid<=dma_cache_read_next_valid;
                if(dma_cache_read_next_valid)begin
                    read_tag<=dma_cache_read_next_tag;
                    read_generation<=dma_cache_read_next_generation;
                    read_entry<=dma_cache_read_next_entry;
                    read_offset<=dma_cache_read_next_offset;
                    read_address<=dma_cache_read_next_address;
                    read_backing<=cache_scan_backing;
                end
            end
        end
        assign dma_read_captured_cache=read_valid;
        assign dma_cache_read_ready=dma_read_ready && read_valid && dma_cache_read_valid &&
            read_tag==dma_offer_tag && read_generation==dma_offer_generation &&
            read_entry==dma_cache_read_entry && read_offset==dma_cache_read_offset &&
            read_address==dma_cache_read_address;
        assign dma_cache_read_backing=read_backing;

        wire unused_cache_outputs = &{1'b0,candidate_enabled,cache_config_accepted,cache_quiet,any_dirty,
            any_pinned,cache_set_shift,cache_ways,cache_lru,cache_entries,global_bytes,lease_write,regions,
            victim_resident,ranks,heads,retire,scan_flags,dma_cache_publish_entry,dma_service_cache};
    end else begin:no_software_cache
        assign cache_config_accepted=0;assign cache_config_cause=0;assign cache_pending=0;
        assign cache_active_base=0;assign cache_active_bytes=0;
        assign cache_probe_causes=0;assign cache_probe_address_valid=0;assign cache_probe_fault_addresses=0;
        assign cache_read=0;assign cache_read_addresses=0;assign cache_scalar_write=0;assign cache_predicate_write=0;
        assign cache_retire_store=0;assign cache_retire_miss=0;assign cache_retire_scalar=0;assign cache_retire_predicate=0;
        assign cache_retire_addresses=0;assign cache_retire_values=0;assign cache_retire_store_bytes=0;
        assign cache_transfer_request=0;assign cache_transfer_issue=0;assign cache_transfer_ready=0;
        assign cache_command_kind=0;assign cache_command_line_shift=0;assign cache_command_set=0;
        assign cache_command_way=0;assign cache_command_victim=0;assign cache_command_dirty=0;
        assign cache_command_source=0;assign cache_command_destination=0;assign cache_command_old_backing=0;
        assign cache_command_lease_base=0;assign cache_command_lease_bytes=0;
        assign cache_consume=0;assign cache_dirty_entries=0;assign cache_scan_backing=0;
        assign cache_fill_install=0;assign cache_fill_set=0;assign cache_fill_way=0;assign cache_fill_backing=0;
        assign cache_writeback_clear=0;assign cache_writeback_entry=0;assign cache_scan_entry=0;
        assign dma_cache_fetch_valid=0;assign dma_cache_fetch_source=0;assign dma_cache_fetch_extent=0;
        assign dma_service_cache=0;assign dma_cache_publish=0;assign dma_cache_publish_entry=0;assign dma_cache_clear=0;
        assign dma_cache_read_valid=0;assign dma_cache_read_entry=0;assign dma_cache_read_address=0;
        assign dma_cache_read_offset=0;assign dma_cache_read_next_valid=0;assign dma_cache_read_next_tag=0;
        assign dma_cache_read_next_generation=0;assign dma_cache_read_next_entry=0;
        assign dma_cache_read_next_address=0;assign dma_cache_read_next_offset=0;
        assign dma_read_captured_cache=0;assign dma_cache_read_ready=0;assign dma_cache_read_backing=0;
        wire unused_cache = &{1'b0,cache_region_base,cache_region_bytes,cache_config_poison,
            cache_config_accepted,cache_config_base,cache_config_word,cache_probe_dword,
            cache_probe_address_poison,cache_probe_store_poison,cache_probe_tags,cache_probe_kind,
            cache_probe_predicate,cache_transfer_ready,cache_consume,cache_fill_install,cache_fill_set,
            cache_fill_way,cache_fill_backing,cache_writeback_clear,cache_writeback_entry,cache_scan_entry,
            cache_read,cache_read_addresses,cache_retire_store,cache_retire_addresses,cache_retire_store_bytes,
            cache_command_kind,cache_command_line_shift,cache_command_set,cache_command_way,cache_command_victim,
            cache_command_dirty,cache_command_old_backing,cache_command_lease_base,cache_command_lease_bytes,
            cache_dirty_entries,cache_scan_backing,dma_service_cache,dma_cache_publish,dma_cache_publish_entry,
            dma_cache_clear,dma_cache_read_valid,dma_cache_read_ready,dma_cache_read_entry,dma_cache_read_address,
            dma_cache_read_backing,dma_cache_read_offset,dma_cache_read_next_tag,dma_cache_read_next_generation,
            dma_cache_read_next_entry,dma_cache_read_next_offset};
    end endgenerate

    function automatic byte_overlap(
        input [63:0] first,first_bytes,second,second_bytes
    );
        byte_overlap=first_bytes!=0 && second_bytes!=0 &&
            {1'b0,first}<{1'b0,second}+{1'b0,second_bytes} &&
            {1'b0,second}<{1'b0,first}+{1'b0,first_bytes};
    endfunction

    wire [1:0] active_ordinary_store=memory_active & memory_store & ~buffered_store;
    wire [1:0] epoch_resource;
    assign epoch_resource[0]=V1_SSB &&
        ((active_ordinary_store[0] && ssb_count!=0 && !handler_active) ||
         (active_appends[0] && ssb_count==16));
    assign epoch_resource[1]=V1_SSB &&
        ((&active_controls) ||
         (active_ordinary_store[1] && ((ssb_count!=0 && !handler_active) || active_appends[0])) ||
         (active_appends[1] && (active_ordinary_store[0] ||
            ssb_count+{4'b0,active_appends[0]}>=5'd16)));
    wire [1:0] local_data_fault=memory_data_fault | gather_fault | async_data_fault |
        {(memory_overlap || gather_overlap),1'b0};
    wire [4:0] memory_cause [0:1];
    wire [1:0] cache_raw_conflict;
    wire [63:0] cache_raw_addresses[0:1];
    for(genvar n=0;n<2;n=n+1)begin:issue_memory_causes
        wire [64:0] local_end={1'b0,memory_address[n]}+65'(memory_width[n]);
        wire [1:0] leased,list_leased;
        for(genvar tag=0;tag<2;tag=tag+1)begin:lease_checks
            wire [63:0] base=dma_lease_bases[tag*64 +:64],bytes=dma_lease_sizes[tag*64 +:64];
            assign leased[tag]=dma_lease_valid[tag] && (dma_lease_writes[tag] || memory_store[n]) &&
                local_end>{1'b0,base} &&
                {1'b0,memory_address[n]}<({1'b0,base}+{1'b0,bytes});
            wire [63:0] list_base=dma_list_bases[tag*64 +:64],list_size=dma_list_sizes[tag*64 +:64];
            assign list_leased[tag]=dma_list_leases[tag] && memory_store[n] &&
                local_end>{1'b0,list_base} && {1'b0,memory_address[n]}<{1'b0,list_base}+{1'b0,list_size};
        end
        wire new_lease=(|dma_prepare) && !dma_copy && !dma_ifetch && dma_bytes!=0 && (!dma_put || memory_store[n]) &&
            local_end>{1'b0,dma_local_base} &&
            {1'b0,memory_address[n]}<({1'b0,dma_local_base}+{1'b0,dma_bytes});
        wire new_list_lease=(|dma_prepare) && dma_list_bytes!=0 && memory_store[n] &&
            local_end>{1'b0,dma_source} &&
            {1'b0,memory_address[n]}<{1'b0,dma_source}+{1'b0,dma_list_bytes};
        wire raw_local=memory_active[n] && (memory_load[n] || memory_store[n]) &&
            byte_overlap(memory_address[n],64'(memory_width[n]),cache_active_base,64'(cache_active_bytes));
        wire raw_dma=dma_prepare[n] && !dma_copy && !dma_ifetch &&
            byte_overlap(dma_local_base,dma_bytes,cache_active_base,64'(cache_active_bytes));
        wire raw_list=dma_prepare[n] && dma_list &&
            byte_overlap(dma_source,dma_list_bytes,cache_active_base,64'(cache_active_bytes));
        assign cache_raw_conflict[n]=V1_CACHE && (raw_local || raw_dma || raw_list);
        assign cache_raw_addresses[n]=raw_list ? dma_source : raw_dma ? dma_local_base : memory_address[n];
        assign memory_cause[n]=(n==0 && cache_configure) ? cache_config_cause :
            cache_probe_active[n] ? cache_probe_causes[n*5 +:5] :
            ssb_busy && memory_active[n] ? 5'd7 :
            (memory_poison_fault[n] || async_poison_fault[n]) ? 5'd3 :
            (local_data_fault[n] || (dma_prepare[n] && (dma_bad_address || dma_bad_size))) ? 5'd1 :
            (epoch_resource[n] || act_exhausted[n] || async_conflict[n] ||
             (dma_prepare[n] && (!dma_command_ready || (&dma_prepare) || cache_command)) ||
             (memory_active[n] && ((|leased) || (|list_leased) || new_lease || new_list_lease)) ||
             cache_raw_conflict[n]) ? 5'd7 : 5'd0;
    end
    wire [4:0] integer_cause [0:1];
    for(genvar n=0;n<2;n=n+1)begin:issue_integer_causes
        assign integer_cause[n]=integer_poison_fault[n] ? 5'd3 :
            privileged_csr[n] ? 5'd8 : illegal_csr[n] ? 5'd6 : 5'd0;
    end
    // Structural faults precede the M, I, F, X and B issue checks.
    wire [4:0] decoded_cause=structural_fault ? 5'd6 :
        memory_cause[0]!=0 ? memory_cause[0] : memory_cause[1]!=0 ? memory_cause[1] :
        integer_cause[0]!=0 ? integer_cause[0] : integer_cause[1]!=0 ? integer_cause[1] :
        parsing_fault ? 5'd4 :
        control_poison_fault ? 5'd3 :
        (resource_fault || (wait_operation && !wait_admissible)) ? 5'd7 : fetch_fault ? 5'd2 :
        explicit_trap ? 5'd10 : 5'd0;
    wire failed_m=memory_cause[0]==0;
    wire cache_fault_addressed=cache_probe_address_valid[failed_m] ||
        (decoded_cause==5'd7 && cache_raw_conflict[failed_m]);
    wire [63:0] failing_local_address=cache_probe_address_valid[failed_m] ?
        cache_probe_fault_addresses[failed_m*64 +:64] :
        decoded_cause==5'd7 && cache_raw_conflict[failed_m] ? cache_raw_addresses[failed_m] :
        dma_prepare[failed_m] ? dma_fault_address :
        gather_fault[failed_m] ? gather_bad_address[failed_m] : memory_address[failed_m];
    wire addressless_data=dma_bad_size && (memory_cause[0]!=0 ? dma_prepare[0] : dma_prepare[1]);
    wire occupied_staging_fault=dma_ifetch && (ifetch_occupied || slot_stage_conflict) &&
        (memory_cause[0]!=0 ? dma_prepare[0] : dma_prepare[1]);
    wire issue_fault=decoded_cause!=0;
    reg [31:0] w;
    reg [30:0] e;
    reg [63:0] a,b,value,immediate;
    reg [61:0] packed_immediate;
    reg [8:0] operation;
    reg [5:0] rd,ra,rb;
    reg active,cond,seen_stop,scalar_result,has_post,source_poison_a,source_poison_b,result_poison;
    reg [27:0] descriptor;
    reg [5:0] shift;
    reg [6:0] field_width;
    reg [63:0] field_mask;
    reg [1:0] predicate_pair;
    reg [3:0] predicate_low, predicate_high;
    reg [5:0] scalar_a_index, scalar_b_index;
    integer k,lane,n_ext,j,bit_index;
    // This scan is independent of target-buffer readiness. Keeping the lookup
    // address outside the execution decoder avoids a combinational feedback path.
    reg [30:0] control_word;
    reg [63:0] preparation_displacement;
    reg [39:0] preparation_bits;
    integer scan;
    always @* begin
        control_word=0;preparation_bits=0;preparation_displacement=0;
        for(scan=0;scan<12;scan=scan+1)begin
            if(scan<bundle_length && bundle_words[scan*32+28 +:3]==4)begin
                control_word=bundle_words[scan*32 +:31];
                preparation_bits={{28{control_word[11]}},control_word[11:0]};
                if(scan+1<bundle_length && bundle_words[(scan+1)*32+28 +:3]==5)
                    preparation_bits={bundle_words[(scan+1)*32 +:28],control_word[11:0]};
                preparation_displacement={{24{preparation_bits[39]}},preparation_bits};
            end
        end
    end
    wire [8:0] control_operation={control_word[30:28],control_word[23:18]};
    assign transfer_register=control_word[14:12];
    assign transfer_register_only=control_operation==OP_BR_REG;
    assign transfer_candidate=issue_predicates[physical_predicate(control_word[27:24],rrb[2:0])] &&
        (control_operation==OP_BR_REG || control_operation==OP_BR_CALL || control_operation==OP_BR_RET);
    assign transfer_address=control_operation==OP_BR_CALL ?
        {32'b0,pc}+{60'b0,bundle_length}+{{46{control_word[17]}},control_word[17:0]} :
        breg[control_operation==OP_BR_REG ? control_word[14:12] : 3'b0];
    assign debug_counter=read_suspended ? suspended_lc : lc;
    assign debug_epilogue=read_suspended ? suspended_ec : ec;
    assign debug_rotation=read_suspended ? suspended_rrb : rrb;
    // Form the lookup address independently of the permission result.
    wire [5:0] restart_source=physical_scalar(bundle_words[11:6],rrb[4:0]);
    assign restart_address=V1_ERET && control_operation==OP_ERET ? {32'b0,saved_epc} :
        V1_REPAIR && restart_source!=0 ? r[restart_source] : 64'b0;
    assign resume_epc=V1_ERET ? saved_epc : 0;
    assign resume_tvec=V1_ERET ? tvec : 0;
    assign resume_tstatus=V1_ERET ? saved_tstatus : 0;
    assign resume_selector=V1_ERET ? {repair_selected,repair_selector} : 0;
    assign debug_predicates=read_suspended ? suspended_predicates : issue_predicates;
    assign dispatch_handler=V1_HANDLER && fault && !pipeline_busy && !handler_active && tvec!=0;
    assign dispatch_pc=tvec;
    assign counter_begin=issue_fire && (special_lc_write || control_operation==OP_LC_SET ||
        control_operation==OP_LOOP_SET || control_operation==OP_BR_CLOOP || control_operation==OP_BR_CTOP);
    assign counted_taken=issue_fire &&
        ((control_operation==OP_BR_CLOOP && lc!=0) || (control_operation==OP_BR_CTOP && (lc!=0 || ec>1)));
    assign preparation_address={32'b0,pc}+{60'b0,bundle_length}+preparation_displacement;
    assign preparation_register=control_word[14:12];
    assign preparation_request=issue_fire && control_operation==OP_BPREP;
    assign accepted_issue=issue_fire;
    assign accepted_halt=issue_fire && stop_halt;
    assign accepted_call=issue_fire && call_write;
    wire resume_hold=resume_request && !resume_approved;
    assign cycle_advance=!halted && ((!fault && (bubble_count!=0 ||
        (waiting && !wait_publish && (!wait_fault || pipeline_busy)) ||
        ((!waiting || wait_publish) && bundle_valid && !resume_hold &&
         ((!issue_fault && !bundle_fault) || pipeline_busy)))) ||
        (fault && (pipeline_busy || dispatch_handler)));
    assign preview_pc=next_pc;
    assign return_address=breg[0];
    assign debug_branch_value=read_suspended ? suspended_branch[debug_branch_register] : breg[debug_branch_register];
    assign pipeline_busy=x_busy || fp_busy || gather_busy || ssb_busy || cache_pending || (|middle_valid) || (|load_valid[0]) || (|load_valid[1]) || (|low_valid[0]) || (|low_valid[1]) || (|high_valid[0]) || (|high_valid[1]);
    assign issue_ready=!halted && !fault && bubble_count==0 && (!waiting || wait_publish);
    assign debug_value=debug_register==0 ? 64'b0 :
        read_suspended ? suspended_scalar[debug_register] : V1_CACHE ? issue_scalar[debug_register] : r[debug_register];
    assign debug_scalar_poison=read_suspended ?
        suspended_scalar_poison[debug_register] : issue_scalar_poison[debug_register];
    assign debug_vector_poison=debug_vector_poison_select;
    always @* begin
        bwrite_en=0;call_write=0;branch_invalidate=0;counter_write=0;counter_value=lc;
        epilogue_write=0;epilogue_value=ec;rotation_write=0;rotation_value=rrb;special_lc_write=0;
        write_en=0; values[0]=0;values[1]=0;destinations[0]=0;destinations[1]=0;
        async_submit=0;async_data_fault=0;async_poison_fault=0;async_tags=0;
        global_request_opcodes=0;global_request_operands=0;global_request_expected=0;
        dma_prepare=0;dma_source=0;dma_destination=0;dma_rows=0;dma_row_bytes=0;dma_stride=0;
        dma_request_tag=0;dma_wait_tag=0;dma_put=0;dma_list=0;dma_copy=0;dma_ifetch=0;
        cache_configure=0;cache_config_poison=0;cache_config_base=0;cache_config_word=0;
        cache_memory=0;cache_probe_active=0;cache_probe_dword=0;
        cache_probe_address_poison=0;cache_probe_store_poison=0;
        cache_probe_kind=0;cache_probe_tags=0;cache_probe_predicate=0;
        wait_operation=0;wait_fence=0;wait_tag=0;wait_destination=0;
        memory_lanes=0;memory_word[0]=0;memory_word[1]=0;
        memory_unsigned=0;memory_load=0;memory_store=0;memory_active=0;product=0;
        buffered_store=0;epoch_control=0;commit_control=0;resource_fault=0;
        act_load=0;act_check=0;tvec_write=0;tvec_value=tvec;
        select_write=0;epc_write=0;status_write=0;window_data_write=0;window_poison_write=0;window_value=0;privileged_csr=0;
        memory_poison_fault=0;memory_data_fault=0;suppressed_load=0;memory_overlap=0;
        integer_poison_fault=0;control_poison_fault=0;lane_poison=0;predicate_force_clear=0;
        vector_memory=0;memory_gather=0;memory_post_write=0;address_offset=0;post_delta=0;has_post=0;
        x_word=0;x_present=0;
        f_word[0]=0;f_word[1]=0;f_desc[0]=0;f_desc[1]=0;
        f_present=0;f_has_extension=0;f_slots=0;
        for(k=0;k<2;k=k+1)begin
            memory_address[k]=0;memory_store_data[k]=0;
            memory_width[k]=0;memory_destination[k]=0;latency[k]=1;
            memory_desc[k]=0;memory_displacement[k]=0;memory_exts[k]=0;
            memory_post_value[k]=0;memory_post_rd[k]=0;
        end
        lane_word[0]=0;lane_word[1]=0;lane_immediate[0]=0;lane_immediate[1]=0;
        lane_extensions[0]=0;lane_extensions[1]=0;lane_descriptor[0]=0;lane_descriptor[1]=0;
        branch_word=0;branch_immediate=0;branch_valid=0;
        next_pc=pc+{28'b0,bundle_length};next_predicates=issue_predicates;predicate_write_mask=0;
        duration=1;stop_halt=0;returning=0;decode_fault=0;fetch_fault=0;fetch_bad_address=0;explicit_trap=0;illegal_csr=0;
        w=0;e=0;a=0;b=0;value=0;immediate=0;packed_immediate=0;
        operation=0;rd=0;ra=0;rb=0;active=0;cond=0;seen_stop=0;
        lane=0;n_ext=0;bit_index=0;
        descriptor=0;shift=0;field_width=0;field_mask=0;predicate_pair=0;scalar_result=0;
        predicate_low=0;predicate_high=0;scalar_a_index=0;scalar_b_index=0;
        source_poison_a=0;source_poison_b=0;result_poison=0;
        if(bundle_length==0 || bundle_length>12)decode_fault=1;
        // Route variable-length syllables to exactly two execution lanes.
        // Do not instantiate one ALU per possible syllable position.
        for(k=0;k<12;k=k+1)begin
            if(k<bundle_length)begin
                w=bundle_words[k*32 +:32];
                if(seen_stop)decode_fault=1;
                if(w[31])seen_stop=1;
                if(w[30:28]!=5)begin
                    packed_immediate={56'b0,w[5:0]};n_ext=0;
                    for(j=1;j<=2;j=j+1)begin
                        if(k+j<bundle_length)begin
                            e=bundle_words[(k+j)*32 +:31];
                            if(e[30:28]==5 && (j==1 || n_ext==1))begin
                                if(j==1)packed_immediate[33:6]=e[27:0];
                                else packed_immediate[61:34]=e[27:0];
                                n_ext=n_ext+1;
                            end
                        end
                    end
                    case(n_ext)
                        0:immediate={{58{w[5]}},w[5:0]};
                        1:immediate={{30{packed_immediate[33]}},packed_immediate[33:0]};
                        default:immediate={{2{packed_immediate[61]}},packed_immediate};
                    endcase
                    if(({w[30:28],w[23:18]}==OP_BGET || {w[30:28],w[23:18]}==OP_BSET || {w[30:28],w[23:18]}==OP_BR_CALL || {w[30:28],w[23:18]}==OP_BR_RET || {w[30:28],w[23:18]}==OP_BR_REG || {w[30:28],w[23:18]}==OP_LC_GET || {w[30:28],w[23:18]}==OP_LC_SET || {w[30:28],w[23:18]}==OP_BR_CLOOP || {w[30:28],w[23:18]}==OP_BR_CTOP || {w[30:28],w[23:18]}==OP_CHK_S || {w[30:28],w[23:18]}==OP_CHK_A || {w[30:28],w[23:18]}==OP_TRAP) && n_ext!=0)decode_fault=1;
                    if({w[30:28],w[23:18]}==OP_BPREP && n_ext>1)decode_fault=1;
                    if(w[30:28]==0)begin
                        if(memory_lanes>=2)decode_fault=1;
                        else begin
                            memory_word[memory_lanes]=w;
                            memory_exts[memory_lanes]=n_ext;
                            memory_desc[memory_lanes]=packed_immediate[33:6];
                            memory_displacement[memory_lanes]=packed_immediate[61:34];
                        end
                        memory_lanes=memory_lanes+1;
                    end else if(w[30:28]==1)begin
                        if(lane>=2)decode_fault=1;
                        else begin
                            lane_word[lane]=w;lane_immediate[lane]=immediate;lane_extensions[lane]=n_ext;
                            lane_descriptor[lane]=packed_immediate[33:6];
                        end
                        lane=lane+1;
                    end else if(V1_VECTOR && w[30:28]==2)begin
                        if(f_slots>=(V1_F ? 2 : 1) || n_ext>1)decode_fault=1;
                        else begin
                            f_word[f_slots]=w[27:0];
                            f_desc[f_slots]=n_ext==0 ? 28'd1 : packed_immediate[33:6];
                            f_has_extension[f_slots]=n_ext!=0;
                            f_present[f_slots]=1;
                        end
                        f_slots=f_slots+1;
                    end else if(V1_CRYPTO && w[30:28]==3)begin
                        if(x_present || n_ext!=0)decode_fault=1;
                        x_word=w[27:0];x_present=1;
                    end else if(w[30:28]==4)begin
                        if(branch_valid)decode_fault=1;
                        branch_word=w;branch_immediate=immediate;branch_valid=1;
                    end else decode_fault=1;
                end
            end
        end
        if(!seen_stop)decode_fault=1;
        for(k=0;k<2;k=k+1)begin
            if(k<lane)begin
                w=lane_word[k];operation={w[30:28],w[23:18]};rd=w[17:12];ra=w[11:6];rb=w[5:0];
                scalar_a_index=physical_scalar(ra,rrb[4:0]);
                scalar_b_index=physical_scalar(rb,rrb[4:0]);
                a=ra==0 ? 64'b0 : issue_scalar[scalar_a_index];b=rb==0 ? 64'b0 : issue_scalar[scalar_b_index];
                active=issue_predicates[physical_predicate(w[27:24],rrb[2:0])];immediate=lane_immediate[k];value=0;
                descriptor=lane_descriptor[k];
                scalar_result=1;
                source_poison_a=V1_POISON && issue_scalar_poison[scalar_a_index];
                source_poison_b=V1_POISON && issue_scalar_poison[scalar_b_index];
                case(operation)
                    OP_MOVI,OP_BGET,OP_LC_GET,OP_MOV_SR:result_poison=0;
                    OP_MOV,OP_ADDI,OP_SHLI,OP_SHRI,OP_SRAI,OP_ROTI,OP_POPC,OP_CLZ,OP_CTZ,OP_BSWAP,
                    OP_VARINT_ELEN,OP_EXTR,OP_TBIT:result_poison=source_poison_a;
                    OP_DEP:result_poison=source_poison_b ||
                        (V1_POISON && issue_scalar_poison[physical_scalar(rd,rrb[4:0])]);
                    OP_SEL:result_poison=issue_predicates[physical_predicate(descriptor[3:0],rrb[2:0])] ?
                        source_poison_a : source_poison_b;
                    default:result_poison=source_poison_a || source_poison_b;
                endcase
                if(!V1_BASE && operation>=OP_CMP_NE && operation<=OP_PNOT)decode_fault=1;
                case(operation)
                    OP_ADD:value=a+b;
                    OP_SUB:value=a-b;
                    OP_AND:value=a&b;
                    OP_OR:value=a|b;
                    OP_XOR:value=a^b;
                    OP_SHL:value=a<<b[5:0];
                    OP_SHR:value=a>>b[5:0];
                    OP_SRA:value=$signed(a)>>>b[5:0];
                    OP_SHLI:value=a<<immediate[5:0];
                    OP_SHRI:value=a>>immediate[5:0];
                    OP_SRAI:value=$signed(a)>>>immediate[5:0];
                    OP_ROT,OP_ROTI:begin
                        if(operation==OP_ROT && lane_extensions[k]!=0)decode_fault=1;
                        shift=operation==OP_ROT ? b[5:0] : immediate[5:0];
                        value=(a>>shift)|(a<<(6'd0-shift));
                    end
                    OP_ANDN,OP_MIN,OP_MAX,OP_MINU,OP_MAXU:begin
                        if(lane_extensions[k]!=0)decode_fault=1;
                        case(operation)
                            OP_ANDN:value=a&~b;
                            OP_MIN:value=$signed(a)<=$signed(b) ? a : b;
                            OP_MAX:value=$signed(a)>=$signed(b) ? a : b;
                            OP_MINU:value=a<=b ? a : b;
                            default:value=a>=b ? a : b;
                        endcase
                    end
                    OP_EXTR,OP_DEP:begin
                        shift=descriptor[5:0];
                        field_width={1'b0,descriptor[11:6]}+7'd1;
                        if(lane_extensions[k]!=1 || descriptor[27:12]!=0 ||
                           {1'b0,shift}+field_width>7'd64 ||
                           (operation==OP_EXTR ? rb!=0 : ra!=0))decode_fault=1;
                        field_mask=64'hffffffffffffffff>>(7'd64-field_width);
                        value=operation==OP_EXTR ? (a>>shift)&field_mask :
                            ((rd==0 ? 64'b0 : issue_scalar[physical_scalar(rd,rrb[4:0])])&~(field_mask<<shift))|((b&field_mask)<<shift);
                    end
                    OP_SEL:begin
                        if(lane_extensions[k]!=1 || descriptor[27:4]!=0)decode_fault=1;
                        value=issue_predicates[physical_predicate(descriptor[3:0],rrb[2:0])] ? a : b;
                    end
                    OP_ADDI:value=a+immediate;
                    OP_MOV:value=a;
                    OP_MOVI:value=immediate;
                    OP_VARINT_LEN:begin
                        if(!V1_X || lane_extensions[k]!=0)decode_fault=1;
                        value=64'(leb128_decode({b[15:0],a})>>64);
                        latency[k]=2;
                    end
                    OP_VARINT_ELEN:begin
                        if(!V1_X || lane_extensions[k]!=0 || rb!=0)decode_fault=1;
                        value=64'(leb128_encoded_length(a));
                    end
                    OP_LC_GET:begin if(ra!=0 || rb!=0)decode_fault=1;value=lc;end
                    OP_BGET:begin
                        if(ra>7 || rb!=0)decode_fault=1;
                        else value=breg[ra[2:0]];
                    end
                    OP_MOV_SR:begin
                        if(!V1_ROTATE || rb!=0 || lane_extensions[k]!=0)decode_fault=1;
                        case(ra)
                            0:value=cycle;
                            1,6,7:value=0; // Mode F, core 0, thread 0.
                            2:value=lc;
                            3:value=ec;
                            4:value={58'b0,rrb};
                            5:value=issue_count;
                            8,9,10,11,12,13,14,15:value=breg[ra[2:0]];
                            16,17,18,19,20,21,22:begin
                                if(!V1_HANDLER)decode_fault=1;
                                case(ra)
                                    16:value={32'b0,tvec};
                                    17:value={32'b0,saved_epc};
                                    18:value={59'b0,saved_fault_cause};
                                    19:value=saved_fault_address_valid ? saved_fault_address : 64'b0;
                                    20:value=saved_fault_cycle;
                                    21:value=saved_ready_cycle;
                                    default:value={62'b0,saved_tstatus};
                                endcase
                            end
                            23:value=1; // This profile enters with reset privilege.
                            30:value=V1_PROFILE_ID;
                            32,33,34:begin
                                if(!V1_REPAIR)decode_fault=1;
                                if(active)begin
                                    if(!handler_active)privileged_csr[k]=1;
                                    else if(ra==32)value={54'b0,repair_selector};
                                    else if(!repair_selected || (ra==34 && saved_bank>1))illegal_csr[k]=1;
                                    else if(ra==34)value={63'b0,saved_bank==0 ?
                                        suspended_scalar_poison[saved_index] : saved_vector_taint};
                                    else begin
                                        case(saved_bank)
                                            0:value=suspended_scalar[saved_index];
                                            1:value=saved_vector_word;
                                            2:value={63'b0,suspended_predicates[saved_index[3:0]]};
                                            default:begin
                                                case(saved_index)
                                                    8:value=suspended_lc;
                                                    9:value=suspended_ec;
                                                    10:value={58'b0,suspended_rrb};
                                                    default:value=suspended_branch[saved_index[2:0]];
                                                endcase
                                            end
                                        endcase
                                    end
                                end
                            end
                            default:decode_fault=1;
                        endcase
                    end
                    OP_MOV_RS:begin
                        scalar_result=0;value=a;integer_poison_fault[k]=active && source_poison_a;
                        if(!V1_ROTATE || w[27:24]!=0 || rb!=0 || bundle_length!=1 || !quiet)
                            decode_fault=1;
                        case(rd)
                            2:begin counter_write=1;counter_value=a;special_lc_write=1;end
                            3:begin epilogue_write=1;epilogue_value=a;end
                            4:begin
                                if(!source_poison_a && a[63:6]!=0)illegal_csr[k]=1;
                                rotation_write=1;rotation_value=a[5:0];
                            end
                            8,9,10,11,12,13,14,15:begin bwrite_en[k]=1;branch_invalidate[rd[2:0]]=1;end
                            16:begin
                                if(!V1_HANDLER || (handler_active && !V1_ERET))decode_fault=1;
                                if(!source_poison_a && a!=0 && a!={32'b0,handler_entry})begin
                                    fetch_fault=1;fetch_bad_address=a;
                                end
                                tvec_write=1;tvec_value=a[31:0];
                            end
                            17,22:begin
                                if(!V1_REPAIR)decode_fault=1;
                                if(!handler_active)privileged_csr[k]=1;
                                else if(rd==17)begin
                                    if(!restart_allowed)begin fetch_fault=1;fetch_bad_address=a;end
                                    epc_write=1;
                                end else begin
                                    if(a>3)illegal_csr[k]=1;
                                    status_write=1;
                                end
                                window_value=a;
                            end
                            32,33,34:begin
                                if(!V1_REPAIR)decode_fault=1;
                                if(!handler_active)privileged_csr[k]=1;
                                else if(rd==32)begin
                                    if(!valid_selector(a))illegal_csr[k]=1;
                                    select_write=1;
                                end else if(!repair_selected ||
                                            (rd==34 && (saved_bank>1 || a>1)) ||
                                            (rd==33 && ((saved_bank==2 && a>1) ||
                                                        (saved_bank==3 && saved_index==10 && a>=64))))
                                    illegal_csr[k]=1;
                                else begin window_data_write=rd==33;window_poison_write=rd==34;end
                                window_value=a;
                            end
                            default:decode_fault=1;
                        endcase
                    end
                    OP_BSET:begin
                        scalar_result=0;
                        if(rd>7 || rb!=0)decode_fault=1;
                        value=a;bwrite_en[k]=active;integer_poison_fault[k]=active && source_poison_a;
                        if(active)branch_invalidate[rd[2:0]]=1;
                    end
                    OP_MUL,OP_MULHU,OP_MULHS:begin
                        product={64'b0,a}*{64'b0,b};
                        case(operation)
                            OP_MUL:begin value=product[63:0];latency[k]=3;end
                            OP_MULHU:begin value=product[127:64];latency[k]=4;end
                            default:begin value=product[127:64]-(a[63]?b:64'b0)-(b[63]?a:64'b0);latency[k]=4;end
                        endcase
                    end
                    OP_POPC:begin value=0;for(bit_index=0;bit_index<64;bit_index=bit_index+1)value=value+{63'b0,a[bit_index]};end
                    OP_CLZ:begin value=64;for(bit_index=0;bit_index<64;bit_index=bit_index+1)if(a[bit_index])value=64'(63-bit_index);end
                    OP_CTZ:begin value=64;for(bit_index=63;bit_index>=0;bit_index=bit_index-1)if(a[bit_index])value=64'(bit_index);end
                    OP_BSWAP:for(bit_index=0;bit_index<8;bit_index=bit_index+1)value[bit_index*8 +:8]=a[(7-bit_index)*8 +:8];
                    OP_CMP_EQ,OP_CMP_LT,OP_CMP_LTU,OP_CMP_NE,OP_CMP_LE,OP_CMP_GT,OP_CMP_GE,
                    OP_CMP_LEU,OP_CMP_GTU,OP_CMP_GEU,OP_TBIT:begin
                        scalar_result=0;
                        case(operation)
                            OP_CMP_EQ:cond=a==b;
                            OP_CMP_LT:cond=$signed(a)<$signed(b);
                            OP_CMP_LTU:cond=a<b;
                            OP_CMP_NE:cond=a!=b;
                            OP_CMP_LE:cond=$signed(a)<=$signed(b);
                            OP_CMP_GT:cond=$signed(a)>$signed(b);
                            OP_CMP_GE:cond=$signed(a)>=$signed(b);
                            OP_CMP_LEU:cond=a<=b;
                            OP_CMP_GTU:cond=a>b;
                            OP_CMP_GEU:cond=a>=b;
                            default:cond=a[rb];
                        endcase
                        if(rd<2 || rd>14 || rd[0] || lane_extensions[k]>(V1_BASE ? 1 : 0) ||
                           descriptor[27:2]!=0)decode_fault=1;
                        else if(active || descriptor[1:0]==1)begin
                            predicate_pair=active ? {!cond,cond} : 2'b00;
                            predicate_low=physical_predicate(rd[3:0],rrb[2:0]);
                            predicate_high=physical_predicate(rd[3:0]+4'd1,rrb[2:0]);
                            // The physical pair can cross the end of the rotating bank.
                            case(descriptor[1:0])
                                2:begin
                                    next_predicates[predicate_low]=next_predicates[predicate_low]&predicate_pair[0];
                                    next_predicates[predicate_high]=next_predicates[predicate_high]&predicate_pair[1];
                                end
                                3:begin
                                    next_predicates[predicate_low]=next_predicates[predicate_low]|predicate_pair[0];
                                    next_predicates[predicate_high]=next_predicates[predicate_high]|predicate_pair[1];
                                end
                                default:begin
                                    next_predicates[predicate_low]=predicate_pair[0];
                                    next_predicates[predicate_high]=predicate_pair[1];
                                end
                            endcase
                            predicate_write_mask[predicate_low]=1;
                            predicate_write_mask[predicate_high]=1;
                            if(active && result_poison)begin
                                predicate_force_clear[predicate_low]=1;
                                predicate_force_clear[predicate_high]=1;
                            end
                        end
                    end
                    OP_PAND,OP_POR,OP_PNOT:begin
                        scalar_result=0;
                        if(lane_extensions[k]!=0 || rd==0 || rd>15 || ra>15 || rb>15 ||
                           (operation==OP_PNOT && rb!=0))decode_fault=1;
                        else if(active)begin
                            case(operation)
                                OP_PAND:cond=issue_predicates[physical_predicate(ra[3:0],rrb[2:0])]&issue_predicates[physical_predicate(rb[3:0],rrb[2:0])];
                                OP_POR:cond=issue_predicates[physical_predicate(ra[3:0],rrb[2:0])]|issue_predicates[physical_predicate(rb[3:0],rrb[2:0])];
                                default:cond=!issue_predicates[physical_predicate(ra[3:0],rrb[2:0])];
                            endcase
                            predicate_low=physical_predicate(rd[3:0],rrb[2:0]);
                            next_predicates[predicate_low]=cond;
                            predicate_write_mask[predicate_low]=1;
                        end
                    end
                    default:decode_fault=1;
                endcase
                lane_poison[k]=scalar_result && result_poison;
                values[k]=lane_poison[k] && operation!=OP_MOV && operation!=OP_SEL ? 64'b0 : value;
                destinations[k]=bwrite_en[k] ? rd : physical_scalar(rd,rrb[4:0]);
                write_en[k]=active && rd!=0 && scalar_result;
            end
        end
        if(x_present)begin
            case(x_word[23:18])
                CRC32C:begin end
                HMIX,CLMUL,CLMULH,PEXT,PDEP,VARINT_D:
                    if(!V1_X)decode_fault=1;
                VARINT_E:if(!V1_X || x_word[5:0]!=0)decode_fault=1;
                SHA256R:if(!V1_X || x_word[17] || x_word[11] || x_word[5:0]!=0)decode_fault=1;
                SHA256MSG:if(!V1_X || x_word[17] || x_word[11] || x_word[5])decode_fault=1;
                VMATCHLEN:if(!V1_X || x_word[11] || x_word[5])decode_fault=1;
                AESENC,AESENCLAST,AESDEC,AESDECLAST:
                    if(x_word[17] || x_word[11] || x_word[5])decode_fault=1;
                default:decode_fault=1;
            endcase
        end
        for(k=0;k<2;k=k+1)begin
            if(k<memory_lanes)begin
                w=memory_word[k];operation={w[30:28],w[23:18]};
                rd=w[17:12];ra=w[11:6];rb=w[5:0];
                scalar_a_index=physical_scalar(ra,rrb[4:0]);
                scalar_b_index=physical_scalar(rd,rrb[4:0]);
                memory_destination[k]=scalar_b_index;
                a=ra==0?64'b0:issue_scalar[scalar_a_index];memory_address[k]=a;
                memory_store_data[k]=rd==0?64'b0:issue_scalar[scalar_b_index];
                memory_active[k]=issue_predicates[physical_predicate(w[27:24],rrb[2:0])];
                address_offset=0;
                case(operation)
                    OP_SC_CFG:begin
                        if(!V1_CACHE || w[27:24]!=0 || rd!=0 || memory_exts[k]!=0 || bundle_length!=1)
                            decode_fault=1;
                        cache_memory[k]=V1_CACHE;
                        cache_configure=V1_CACHE;
                        cache_config_base=a;
                        cache_config_word=issue_scalar[physical_scalar(rb,rrb[4:0])];
                        cache_config_poison=V1_POISON && (issue_scalar_poison[scalar_a_index] ||
                            issue_scalar_poison[physical_scalar(rb,rrb[4:0])]);
                        memory_active[k]=0;
                    end
                    OP_SC_LDW,OP_SC_LDD,OP_SC_STW,OP_SC_STD:begin
                        if(!V1_CACHE || memory_exts[k]!=0 || rb==0 || rb>15)decode_fault=1;
                        cache_memory[k]=V1_CACHE;
                        cache_probe_active[k]=V1_CACHE && memory_active[k];
                        cache_probe_kind[k*3 +:3]=(operation==OP_SC_STW || operation==OP_SC_STD) ? 3'd1 : 3'd0;
                        cache_probe_dword[k]=operation==OP_SC_LDD || operation==OP_SC_STD;
                        cache_probe_predicate[k*4 +:4]=physical_predicate(rb[3:0],rrb[2:0]);
                        cache_probe_address_poison[k]=V1_POISON && issue_scalar_poison[scalar_a_index];
                        cache_probe_store_poison[k]=V1_POISON && issue_scalar_poison[scalar_b_index];
                        memory_active[k]=0;
                    end
                    OP_SC_FILL,OP_SC_FLUSH,OP_SC_PIN,OP_SC_UNPIN,OP_SC_INV:begin
                        if(!V1_CACHE || w[27:24]!=0 || rd!=0 || rb!=0)
                            decode_fault=1;
                        if(operation==OP_SC_FILL || operation==OP_SC_FLUSH)begin
                            if(memory_exts[k]!=1 || memory_desc[k][27:1]!=0 ||
                               (operation==OP_SC_FLUSH && ra!=0))decode_fault=1;
                            cache_probe_tags[k]=memory_desc[k][0];
                        end else if(memory_exts[k]!=0)decode_fault=1;
                        cache_memory[k]=V1_CACHE;
                        cache_probe_active[k]=V1_CACHE && memory_active[k];
                        cache_probe_kind[k*3 +:3]=operation==OP_SC_FILL ? 3'd2 : operation==OP_SC_FLUSH ? 3'd3 :
                            operation==OP_SC_PIN ? 3'd4 : operation==OP_SC_UNPIN ? 3'd5 : 3'd6;
                        cache_probe_address_poison[k]=V1_POISON && issue_scalar_poison[scalar_a_index];
                        memory_active[k]=0;
                    end
                    OP_DMA_GET,OP_DMA_GET2D,OP_DMA_PUT,OP_DMA_COPY,OP_DMA_GATHER,OP_DMA_SCATTER,OP_IFETCH:begin
                        if(!V1_DMA || w[27:24]!=0 || memory_exts[k]!=1 ||
                           (operation==OP_DMA_PUT && !V1_DMA_PUT) ||
                           (operation==OP_DMA_COPY && !V1_DMA_COPY) ||
                           (operation==OP_IFETCH && !V1_IFETCH) ||
                           ((operation==OP_DMA_GATHER || operation==OP_DMA_SCATTER) && !V1_DMA_LIST) ||
                           memory_desc[k][2:1]!=0 ||
                           (operation==OP_DMA_GET2D ? memory_desc[k][27:15]!=0 :
                            (operation==OP_DMA_GATHER || operation==OP_DMA_SCATTER) ?
                            memory_desc[k][27:9]!=0 : memory_desc[k][27:3]!=0))
                            decode_fault=1;
                        dma_prepare[k]=V1_DMA;
                        if(V1_DMA)begin
                            dma_source=a;dma_destination=memory_store_data[k];
                            dma_put=(operation==OP_DMA_PUT || operation==OP_DMA_SCATTER) && V1_DMA_PUT;
                            dma_copy=operation==OP_DMA_COPY && V1_DMA_COPY;
                            dma_ifetch=operation==OP_IFETCH && V1_IFETCH;
                            dma_list=(operation==OP_DMA_GATHER || operation==OP_DMA_SCATTER) && V1_DMA_LIST;
                            dma_rows=operation==OP_DMA_GET2D || dma_list ? issue_scalar[w[5:0]] : 64'd1;
                            dma_row_bytes=operation==OP_DMA_GET2D || dma_list ?
                                issue_scalar[memory_desc[k][8:3]] : issue_scalar[w[5:0]];
                            dma_stride=operation==OP_DMA_GET2D ? issue_scalar[memory_desc[k][14:9]] : 64'b0;
                            dma_request_tag=memory_desc[k][0];
                        end
                        memory_active[k]=0;
                    end
                    OP_DMA_WAIT:begin
                        if(!V1_DMA || w[27:24]!=0 || w[17:13]!=0 || w[11:0]!=0 || bundle_length!=1)
                            decode_fault=1;
                        wait_operation=V1_DMA;
                        dma_wait_tag=w[12];
                        memory_active[k]=0;
                    end
                    OP_LDG_ASYNC,OP_STG,OP_AMO_ADD,OP_AMO_SWAP,OP_AMO_CAS:begin
                        if(!V1_ASYNC || rd>15 || w[27:24]!=0 ||
                           (operation==OP_LDG_ASYNC && w[5:0]!=0) ||
                           (operation==OP_AMO_CAS ?
                            (memory_exts[k]!=1 || memory_desc[k][27:6]!=0) : memory_exts[k]!=0))
                            decode_fault=1;
                        async_submit[k]=V1_ASYNC;
                        async_tags[k*4 +:4]=rd[3:0];
                        if(V1_ASYNC)begin
                            global_request_opcodes[k*6 +:6]=operation[5:0];
                            if(operation!=OP_LDG_ASYNC)
                                global_request_operands[k*64 +:64]=issue_scalar[w[5:0]];
                            if(operation==OP_AMO_CAS)
                                global_request_expected[k*64 +:64]=issue_scalar[memory_desc[k][5:0]];
                        end
                        async_poison_fault[k]=V1_ASYNC && V1_POISON && (issue_scalar_poison[scalar_a_index] ||
                            (operation!=OP_LDG_ASYNC && issue_scalar_poison[w[5:0]]) ||
                            (operation==OP_AMO_CAS && issue_scalar_poison[memory_desc[k][5:0]]));
                        // The projection uses the reference DRAM and shared
                        // geometry and admits no remote-local owned ranges.
                        async_data_fault[k]=V1_ASYNC && (a[2:0]!=0 ||
                            !((a[63:60]==0 && a[59:30]==0) || (a[63:60]==1 && a[59:25]==0)));
                        memory_active[k]=0;
                    end
                    OP_LDG_WAIT,OP_FENCE:begin
                        if(!V1_ASYNC || w[27:24]!=0 || w[5:0]!=0 || memory_exts[k]!=0 ||
                           bundle_length!=1 || ra>15 || (operation==OP_FENCE && rd!=0))
                            decode_fault=1;
                        wait_operation=V1_ASYNC;
                        wait_fence=operation==OP_FENCE;
                        if(wait_fence && ra!=0)decode_fault=1;
                        wait_tag=ra[3:0];wait_destination=scalar_b_index;
                        memory_active[k]=0;
                    end
                    {3'd0,VLD},{3'd0,VST}:begin
                        if(!V1_VECTOR || rd>31)decode_fault=1;
                        vector_memory[k]=1;
                        memory_destination[k]={1'b0,physical_vector(rd[4:0],rrb[3:0])};
                        memory_load[k]=operation[5:0]==VLD;
                        memory_store[k]=operation[5:0]==VST;
                        memory_width[k]=32;
                    end
                    {3'd0,VGATHER}:begin
                        if(!V1_BASE || V1_DMA || rd>31 || w[5] || memory_exts[k]!=0)decode_fault=1;
                        memory_gather[k]=1;
                        memory_destination[k]={1'b0,physical_vector(rd[4:0],rrb[3:0])};
                    end
                    OP_LD_LSD,OP_LD_S,OP_LD_A,OP_LD_C,OP_LD_SA:begin
                        if(operation==OP_LD_S && !V1_POISON)decode_fault=1;
                        act_load[k]=operation==OP_LD_A || operation==OP_LD_C || operation==OP_LD_SA;
                        act_check[k]=operation==OP_LD_C;
                        if(act_load[k] && !V1_ACT)decode_fault=1;
                        memory_load[k]=1;memory_width[k]=8;
                    end
                    OP_LD_LSH,OP_LD_LSH_U:begin
                        if(!V1_BASE)decode_fault=1;
                        memory_load[k]=1;memory_width[k]=2;memory_unsigned[k]=operation==OP_LD_LSH_U;
                    end
                    OP_LD_LSB:begin
                        if(!V1_BASE)decode_fault=1;
                        memory_load[k]=1;memory_width[k]=1;
                    end
                    OP_ST_LSH:begin
                        if(!V1_BASE)decode_fault=1;
                        memory_store[k]=1;memory_width[k]=2;
                    end
                    OP_LD_LSW:begin memory_load[k]=1;memory_width[k]=4;end
                    OP_V1_LD_LSW_U:begin
                        if(!V1_ENCODING)decode_fault=1;
                        memory_load[k]=1;memory_width[k]=4;memory_unsigned[k]=1;
                    end
                    OP_LD_LSB_U:begin memory_load[k]=1;memory_width[k]=1;memory_unsigned[k]=1;end
                    OP_ST_LSD:begin memory_store[k]=1;memory_width[k]=8;end
                    OP_ST_S:begin
                        if(!V1_SSB)decode_fault=1;
                        memory_store[k]=1;memory_width[k]=8;buffered_store[k]=1;
                    end
                    OP_SCOMMIT,OP_SABORT:begin
                        if(!V1_SSB || memory_exts[k]!=0 || w[17:0]!=0)decode_fault=1;
                        epoch_control[k]=1;
                        commit_control[k]=operation==OP_SCOMMIT;
                    end
                    OP_ST_LSW:begin memory_store[k]=1;memory_width[k]=4;end
                    OP_ST_LSB:begin memory_store[k]=1;memory_width[k]=1;end
                    default:decode_fault=1;
                endcase
                if(!cache_memory[k] && !async_submit[k] && !dma_prepare[k] && !wait_operation &&
                   !memory_gather[k] && !epoch_control[k] && (vector_memory[k] || V1_BASE))begin
                    if(memory_exts[k]==0)begin
                        has_post=w[5:0]!=0;
                        case(memory_width[k])
                            32:post_delta={{53{w[5]}},w[5:0],5'b0};
                            8:post_delta={{55{w[5]}},w[5:0],3'b0};
                            4:post_delta={{56{w[5]}},w[5:0],2'b0};
                            2:post_delta={{57{w[5]}},w[5:0],1'b0};
                            default:post_delta={{58{w[5]}},w[5:0]};
                        endcase
                    end else begin
                        if(w[5:0]!=0 || memory_desc[k][27:17]!=0 ||
                           (memory_desc[k][16] && memory_exts[k]==2) ||
                           (!memory_desc[k][16] && memory_desc[k][15:0]!=0))decode_fault=1;
                        has_post=memory_desc[k][16];
                        post_delta={{48{memory_desc[k][15]}},memory_desc[k][15:0]};
                        if(memory_exts[k]==2)
                            address_offset={{36{memory_displacement[k][27]}},memory_displacement[k]};
                    end
                    if(has_post && (buffered_store[k] || operation==OP_LD_S || act_load[k] || (memory_load[k] && !vector_memory[k] && rd==ra)))
                        decode_fault=1;
                    memory_post_write[k]=memory_active[k] && has_post && ra!=0;
                    memory_post_rd[k]=scalar_a_index;
                    memory_post_value[k]=a+post_delta;
                end else if(V1_ENCODING && !cache_memory[k] && !async_submit[k] && !dma_prepare[k] && !wait_operation &&
                            !memory_gather[k] && !epoch_control[k] && (memory_exts[k]!=0 || w[5:0]!=0))
                    decode_fault=1;
                memory_address[k]=a+address_offset;
                if(memory_active[k] && !epoch_control[k])begin
                    memory_poison_fault[k]=V1_POISON &&
                        (issue_scalar_poison[scalar_a_index] ||
                        (memory_store[k] && (vector_memory[k] ? vector_poison[memory_destination[k][4:0]] :
                                                              issue_scalar_poison[scalar_b_index])) ||
                        (memory_gather[k] && vector_poison[physical_vector(w[4:0],rrb[3:0])]));
                    if(!memory_gather[k] &&
                       ((address_offset[63] ? memory_address[k]>a : memory_address[k]<a) ||
                       memory_address[k]>64'(LOCAL_BYTES)-64'(memory_width[k]) ||
                       (memory_address[k] & (64'(memory_width[k])-1))!=0))begin
                        if(operation==OP_LD_S || operation==OP_LD_SA)suppressed_load[k]=1;
                        else memory_data_fault[k]=1;
                    end
                end
            end
        end
        if(memory_lanes==2 && (&memory_active) && !(|memory_gather) &&
            !(|suppressed_load) && !(|epoch_control) && (|memory_store))begin
            if(memory_address[0]<memory_address[1]+64'(memory_width[1]) &&
               memory_address[1]<memory_address[0]+64'(memory_width[0]))memory_overlap=1;
        end
        if(V1_SSB)begin
            if((|epoch_control) && bundle_length!=1 &&
               (bundle_length!=2 || epoch_control!=2'b11 || commit_control[0]==commit_control[1]))
                decode_fault=1;
        end
        if(branch_valid)begin
            w=branch_word;operation={w[30:28],w[23:18]};active=issue_predicates[physical_predicate(w[27:24],rrb[2:0])];
            case(operation)
                OP_BR:if(active)begin next_pc=pc+{28'b0,bundle_length}+{{14{w[17]}},w[17:0]};duration=3;end
                OP_BR_CALL:begin
                    if(w[27:24]!=0 || bundle_length!=1 || !quiet || rrb!=0)decode_fault=1;
                    next_pc=pc+{28'b0,bundle_length}+{{14{w[17]}},w[17:0]};duration=prepared_ready?1:3;
                    if(next_pc>=program_words)begin fetch_fault=1;fetch_bad_address={32'b0,next_pc};end
                    call_write=1;branch_invalidate[0]=1;
                end
                OP_BR_RET:begin
                    if(w[27:24]!=0 || w[17:0]!=0 || bundle_length!=1 || !quiet || rrb!=0)decode_fault=1;
                    if(!return_allowed)begin fetch_fault=1;fetch_bad_address=breg[0];end
                    next_pc=breg[0][31:0];duration=prepared_ready?1:3;
                end
                OP_LC_SET:begin
                    if(w[27:24]!=0 || w[17:12]!=0 || w[5:0]!=0)decode_fault=1;
                    counter_write=1;
                    counter_value=w[11:6]==0 ? 64'b0 : issue_scalar[physical_scalar(w[11:6],rrb[4:0])];
                    control_poison_fault=V1_POISON && issue_scalar_poison[physical_scalar(w[11:6],rrb[4:0])];
                end
                OP_LOOP_SET:begin
                    if(!V1_ROTATE || w[27:24]!=0 || bundle_length!=1 || !quiet)decode_fault=1;
                    counter_write=1;
                    counter_value=w[11:6]==0 ? 64'b0 : issue_scalar[physical_scalar(w[11:6],rrb[4:0])];
                    control_poison_fault=V1_POISON && issue_scalar_poison[physical_scalar(w[11:6],rrb[4:0])];
                    epilogue_write=1;epilogue_value={52'b0,w[17:12],w[5:0]};
                    rotation_write=1;rotation_value=0;
                    next_predicates[15:8]=8'b1;
                    predicate_write_mask[15:8]=8'hff;
                end
                OP_BR_CLOOP,OP_BR_CTOP:begin
                    if(w[27:24]!=0 || (operation==OP_BR_CTOP &&
                        (!V1_ROTATE || (|predicate_write_mask[15:8]))))decode_fault=1;
                    if(lc!=0 || (operation==OP_BR_CTOP && ec>1))begin
                        next_pc=pc+{28'b0,bundle_length}+{{14{w[17]}},w[17:0]};
                        if(lc!=0)begin counter_write=1;counter_value=lc-1;end
                        else begin epilogue_write=1;epilogue_value=ec-1;end
                        if(operation==OP_BR_CTOP)begin
                            rotation_write=1;rotation_value=rrb-6'd1;
                            predicate_low=physical_predicate(4'd15,rrb[2:0]);
                            next_predicates[predicate_low]=lc!=0;
                            predicate_write_mask[predicate_low]=1;
                        end
                        if(next_pc>pc || next_pc>=program_words)begin fetch_fault=1;fetch_bad_address={32'b0,next_pc};end
                    end
                end
                OP_BPREP:begin
                    if(w[27:24]!=0 || w[17:15]!=0)decode_fault=1;
                    if(preparation_address>={32'b0,program_words})begin fetch_fault=1;fetch_bad_address=preparation_address;end
                end
                OP_BR_REG:begin
                    if(w[17:15]!=0 || w[11:0]!=0)decode_fault=1;
                    if(active)begin
                        if(!prepared_token || transfer_address>={32'b0,program_words})begin
                            fetch_fault=1;fetch_bad_address=transfer_address;
                        end
                        next_pc=transfer_address[31:0];duration=prepared_ready?1:3;
                    end
                end
                OP_CHK_S,OP_CHK_A:begin
                    if(operation==OP_CHK_S ? !V1_POISON : !V1_ACT)decode_fault=1;
                    scalar_a_index=physical_scalar(w[17:12],rrb[4:0]);
                    if(active && (issue_scalar_poison[scalar_a_index] ||
                       (operation==OP_CHK_A && !act_valid[scalar_a_index])))begin
                        next_pc=pc+{28'b0,bundle_length}+{{20{w[11]}},w[11:0]};
                        duration=3;
                        if(next_pc>=program_words)begin fetch_fault=1;fetch_bad_address={32'b0,next_pc};end
                    end
                end
                OP_TRAP:begin
                    if(!V1_TRAP || w[27:24]!=0 || w[17:0]!=0 || bundle_length!=1)decode_fault=1;
                    explicit_trap=1;
                end
                OP_ERET:begin
                    returning=V1_ERET;
                    if(!V1_ERET || w[27:24]!=0 || w[17:0]!=0 || bundle_length!=1)decode_fault=1;
                    else if(!handler_active)privileged_csr[0]=1;
                    else if(!quiet || ssb_count!=0 || act_valid!=0)resource_fault=1;
                    else if(!restart_allowed || saved_epc>=user_program_words)begin
                        fetch_fault=1;fetch_bad_address={32'b0,saved_epc};
                    end
                    // The trusted host checks all recovery policies, including TSTATUS,
                    // against one complete suspended-state contract.
                    next_pc=saved_epc;
                end
                OP_NOP_N:if(active)duration=V1_ENCODING && branch_immediate==0 ? 64'd1 : branch_immediate;
                OP_HALT:if(active)begin
                    stop_halt=1;
                    if((V1_SSB || V1_ASYNC || V1_DMA) && !quiet)resource_fault=1;
                end
                default:decode_fault=1;
            endcase
        end
        next_predicates=next_predicates & ~predicate_force_clear;
    end
    wire issue_eligible=issue_ready && bundle_valid && !issue_fault && !bundle_fault;
    assign resume_request=issue_eligible && returning;
    assign wait_prefetch=issue_eligible && !resume_hold && wait_operation;
    assign issue_fire=issue_eligible && !resume_hold && !wait_operation;
    assign debug_local_ready=!ssb_busy;

    for(genvar n=0;n<2;n=n+1)begin:act_lookup
        wire [5:0] destination=memory_destination[n];
        wire [LOCAL_WORD_BITS-1:0] address=memory_address[n][LOCAL_WORD_BITS+2:3];
        assign act_retained[n]=V1_ACT && act_check[n] && act_valid[destination] &&
            act_addresses[destination*LOCAL_WORD_BITS +:LOCAL_WORD_BITS]==address;
        assign act_record[n]=V1_ACT && act_load[n] && memory_active[n] && destination!=0 &&
            !memory_data_fault[n] && !memory_poison_fault[n] && !suppressed_load[n] && !act_retained[n];
    end
    assign act_exhausted[0]=act_record[0] && (&act_generation);
    assign act_exhausted[1]=act_record[1] &&
        ((&act_generation) || (act_record[0] && (&act_generation[127:1])));

    always @* begin
        act_remove=0;
        if(V1_ACT && fault && !pipeline_busy && !handler_active && trap_register_write && trap_register!=0)
            act_remove[trap_register]=1;
        for(integer n=0;n<2;n=n+1)
            if(V1_ACT && issue_fire && !handler_active)begin
                if(write_en[n])act_remove[destinations[n]]=1;
                if(memory_active[n] && memory_load[n] && !vector_memory[n] &&
                   memory_destination[n]!=0 && !act_retained[n])
                    act_remove[memory_destination[n]]=1;
                if(memory_post_write[n])act_remove[memory_post_rd[n]]=1;
                if(f_scalar_issue[n])act_remove[f_scalar_destination[n]]=1;
            end
        if(V1_ACT && issue_fire && !handler_active && x_scalar_issue)
            act_remove[x_scalar_destination]=1;
        if(repair_issue && saved_bank==0 && saved_index!=0)
            act_remove[saved_index]=1;
    end

    generate if(V1_ACT)begin:alias_capture
        wire [2*LOCAL_WORD_BITS-1:0] local_addresses={
            memory_address[1][LOCAL_WORD_BITS+2:3],memory_address[0][LOCAL_WORD_BITS+2:3]};
        strata_act #(.WORD_BITS(LOCAL_WORD_BITS)) table_state(
            .clk(clk),.reset(reset),.remove(act_remove),.install(act_record & {2{issue_fire}}),
            .install_registers({memory_destination[1],memory_destination[0]}),
            .install_addresses(local_addresses),
            .store(memory_store & memory_active & {2{issue_fire}}),
            .store_addresses(local_addresses),.store_vector(vector_memory),
            .host_store(host_local_write),.host_address(host_local_address),
            .commit_publication(ssb_publishing),.commit_count(ssb_count),
            .commit_addresses(ssb_addresses),.generation(act_generation),
            .register_valid(act_valid),.register_addresses(act_addresses));
    end else begin:no_alias_capture
        assign act_generation=0;
        assign act_valid=0;
        assign act_addresses=0;
    end endgenerate
    wire unused_act_remove = &{1'b0,act_remove};

    // An aligned eight-byte speculative store can cover only one local word.
    // Selecting its newest writer therefore implements byte precedence for
    // scalar subwords, vector slices and gathers without masking each byte.
    function automatic [64:0] epoch_word(
        input [LOCAL_WORD_BITS-1:0] address,
        input [4:0] count,
        input [16*LOCAL_WORD_BITS-1:0] addresses,
        input [1023:0] data
    );
        integer entry;
        begin
            epoch_word=0;
            for(entry=0;entry<16;entry=entry+1)
                if(5'(entry)<count && address==addresses[entry*LOCAL_WORD_BITS +:LOCAL_WORD_BITS])
                    epoch_word={1'b1,data[entry*64 +:64]};
        end
    endfunction

    generate if(V1_SSB)begin:store_epoch
        strata_store_buffer #(.WORD_ADDRESS_BITS(LOCAL_WORD_BITS)) buffer(
            .clk(clk),.reset(reset),
            .append(active_appends & {2{issue_fire}}),
            .append_address({memory_address[1][LOCAL_WORD_BITS+2:3],memory_address[0][LOCAL_WORD_BITS+2:3]}),
            .append_data({memory_store_data[1],memory_store_data[0]}),
            .commit(issue_fire && (|(active_controls & commit_control))),
            .discard(issue_fire && (|(active_controls & ~commit_control))),
            .count(ssb_count),.busy(ssb_busy),.publishing(ssb_publishing),
            .entry_addresses(ssb_addresses),.entry_data(ssb_data),
            .write_enable(commit_write),.write_address(commit_address),.write_data(commit_data));
    end else begin:no_store_epoch
        assign ssb_count=0;
        assign ssb_busy=0;
        assign ssb_publishing=0;
        assign ssb_addresses=0;
        assign ssb_data=0;
        assign commit_write=0;
        assign commit_address=0;
        assign commit_data=0;
    end endgenerate
    wire unused_ssb_ports = &{1'b0,ssb_publishing,ssb_addresses,ssb_data,commit_write,commit_address,commit_data};
    integer i,stage,exec_slot,write_slot;
    always @(posedge clk)begin
        if(reset)begin
            instruction_pc<=bootstrap_pc;waiting_pc<=0;cycle<=V1_ENCODING && startup_boundary?64'd1:64'd0;lc<=0;ec<=0;rrb<=0;issue_count<=0;halted<=0;fault<=0;fault_cycle<=0;fault_pc<=0;fault_cause<=0;predicates<=16'b1;bubble_count<=0;
            middle_valid<=0;scalar_poison<=0;fault_address<=0;fault_address_valid<=0;
            handler_active<=0;tvec<=0;repair_selector<=0;repair_selected<=0;
            saved_epc<=0;saved_tstatus<=0;
            saved_fault_pc<=0;saved_fault_cause<=0;saved_fault_address_valid<=0;
            saved_fault_address<=0;saved_fault_cycle<=0;saved_ready_cycle<=0;
            for(i=0;i<64;i=i+1)r[i]<=0;
            for(i=0;i<8;i=i+1)breg[i]<=0;
            for(i=0;i<2;i=i+1)begin load_valid[i]<=0;low_valid[i]<=0;high_valid[i]<=0;end
        end else if(dispatch_handler)begin
            for(i=0;i<64;i=i+1)begin
                suspended_scalar[i]<=r[i];
                case(i)
                    4:r[i]<=handler_stack_floor;
                    7:r[i]<=handler_stack_top;
                    default:r[i]<=0;
                endcase
            end
            for(i=0;i<8;i=i+1)begin suspended_branch[i]<=breg[i];breg[i]<=0;end
            suspended_scalar_poison<=scalar_poison;scalar_poison<=0;
            suspended_predicates<=predicates;predicates<=16'b1;
            suspended_lc<=lc;suspended_ec<=ec;suspended_rrb<=rrb;
            lc<=0;ec<=0;rrb<=0;
            saved_fault_pc<=fault_pc;saved_fault_cause<=fault_cause;
            saved_epc<=fault_pc;saved_tstatus<=1;
            saved_fault_address_valid<=fault_address_valid;saved_fault_address<=fault_address;
            saved_fault_cycle<=fault_cycle;saved_ready_cycle<=cycle;
            handler_active<=1;instruction_pc<=dispatch_pc;cycle<=cycle+1;fault<=0;
            repair_selector<=0;repair_selected<=0;
        end else if(issue_fire && returning)begin
            for(i=0;i<64;i=i+1)r[i]<=suspended_scalar[i];
            for(i=0;i<8;i=i+1)breg[i]<=suspended_branch[i];
            scalar_poison<=suspended_scalar_poison;
            predicates<=suspended_predicates;
            lc<=suspended_lc;ec<=suspended_ec;rrb<=suspended_rrb;
            handler_active<=0;
            instruction_pc<=saved_epc;cycle<=cycle+1;issue_count<=issue_count+1;
        end else begin
            if(fault && !pipeline_busy && fault_cause!=5'd11)begin
                if(trap_register_write && trap_register!=0)begin
                    r[trap_register]<=trap_value;
                    scalar_poison[trap_register]<=0;
                end
                if(trap_counter_write)lc<=trap_value;
                if(trap_branch_write)breg[trap_branch_register]<=trap_value;
                if(trap_resume)begin fault<=0;bubble_count<=0;end
            end
            if(wait_publish)begin
                issue_count<=issue_count+1;
                if(wait_result_register!=0)begin
                    r[wait_result_register]<=wait_result_value;
                    scalar_poison[wait_result_register]<=0;
                end
            end
            for(i=0;i<2;i=i+1)begin
                if(cache_scalar_write[i])begin
                    r[cache_retire_scalar[i*6 +:6]]<=cache_retire_values[i*64 +:64];
                    scalar_poison[cache_retire_scalar[i*6 +:6]]<=0;
                end
                if(cache_predicate_write[i])
                    predicates[cache_retire_predicate[i*4 +:4]]<=cache_retire_miss[i];
            end
            // Older writebacks drain before host handler servicing.
            if(x_wb2)begin r[x_wb2_rd]<=x_wb2_value;scalar_poison[x_wb2_rd]<=x_poison2;end
            if(x_wb3)begin r[x_wb3_rd]<={58'b0,x_wb3_value};scalar_poison[x_wb3_rd]<=x_poison3;end
            middle_valid<=0;
            for(exec_slot=0;exec_slot<2;exec_slot=exec_slot+1)
                for(write_slot=0;write_slot<5;write_slot=write_slot+1)
                    if(f_write_valid[exec_slot][write_slot] && !f_write_vector[exec_slot][write_slot])begin
                        r[f_write_register[exec_slot][write_slot*6 +:6]]<=f_write_data[exec_slot][write_slot*256 +:64];
                        scalar_poison[f_write_register[exec_slot][write_slot*6 +:6]]<=f_write_poison[exec_slot][write_slot];
                    end
            for(i=0;i<2;i=i+1)begin
                if(middle_valid[i])begin r[middle_rd[i]]<=middle_data[i];scalar_poison[middle_rd[i]]<=middle_poison[i];end
                if(load_valid[i][0] && load_rd[i][0]!=0)begin r[load_rd[i][0]]<=load_data[i];scalar_poison[load_rd[i][0]]<=load_poison_writeback[i];end
                if(low_valid[i][0] && low_rd[i][0]!=0)begin r[low_rd[i][0]]<=low_data[i][0];scalar_poison[low_rd[i][0]]<=low_poison[i][0];end
                if(high_valid[i][0] && high_rd[i][0]!=0)begin r[high_rd[i][0]]<=high_data[i][0];scalar_poison[high_rd[i][0]]<=high_poison[i][0];end
                load_valid[i]<={1'b0,load_valid[i][1]};low_valid[i]<={1'b0,low_valid[i][1]};high_valid[i]<={1'b0,high_valid[i][2:1]};
                load_data[i]<=load_suppressed[i] ? 64'b0 :
                    load_retained[i] ? retained_data[i] : load_converted[i];
                load_poison_writeback[i]<=load_suppressed[i] || (load_retained[i] && retained_poison[i]);
                load_rd[i][0]<=load_rd[i][1];
                low_poison[i][0]<=low_poison[i][1];
                high_poison[i][1:0]<=high_poison[i][2:1];
                low_data[i][0]<=low_data[i][1];low_rd[i][0]<=low_rd[i][1];
                for(stage=0;stage<2;stage=stage+1)begin high_data[i][stage]<=high_data[i][stage+1];high_rd[i][stage]<=high_rd[i][stage+1];end
            end
            if(!halted && !fault)begin
                if(waiting && wait_fault)begin
                    fault<=1;fault_pc<=waiting_pc;fault_cycle<=cycle;
                    fault_cause<=deadline_fault ? 5'd5 : 5'd9;
                    fault_address_valid<=0;fault_address<=0;
                    if(pipeline_busy)cycle<=cycle+1;
                end else if(waiting && !wait_publish)cycle<=cycle+1;
                else if(bubble_count!=0)begin bubble_count<=bubble_count-1;cycle<=cycle+1;end
                else if(bundle_valid && !resume_hold)begin
                    if(issue_fault || bundle_fault)begin
                        fault<=1;fault_pc<=pc;fault_cycle<=cycle;fault_cause<=handler_active ? 5'd11 : bundle_fault ? 5'd2 : decoded_cause;
                        fault_address_valid<=bundle_fault || (decoded_cause==5'd1 && !addressless_data) ||
                                             (decoded_cause==5'd7 && (occupied_staging_fault || cache_fault_addressed)) || decoded_cause==5'd2 ||
                                             structural_fault;
                        if(bundle_fault || structural_fault)fault_address<={32'b0,pc};
                        else if(decoded_cause==5'd1 || (decoded_cause==5'd7 && (occupied_staging_fault || cache_fault_addressed)))
                            fault_address<=failing_local_address;
                        else if(decoded_cause==5'd2)fault_address<=fetch_bad_address;
                        else fault_address<=0;
                        if(pipeline_busy)cycle<=cycle+1;
                    end
                    else if(wait_prefetch)begin
                        waiting_pc<=pc;instruction_pc<=next_pc;cycle<=cycle+1;
                    end else begin
                        for(i=0;i<2;i=i+1)begin
                            if(memory_active[i] && memory_load[i] && !vector_memory[i] &&
                               (!V1_ENCODING || memory_destination[i]!=0))load_valid[i][1]<=1;
                            if(memory_post_write[i])begin
                                r[memory_post_rd[i]]<=memory_post_value[i];
                                scalar_poison[memory_post_rd[i]]<=0;
                            end
                            if(bwrite_en[i])breg[destinations[i][2:0]]<=values[i];
                            if(write_en[i])begin
                                case(latency[i])
                                    2:begin middle_valid[i]<=1;middle_rd[i]<=destinations[i];middle_data[i]<=values[i];middle_poison[i]<=lane_poison[i];end
                                    3:begin low_valid[i][1]<=1;low_rd[i][1]<=destinations[i];low_data[i][1]<=values[i];low_poison[i][1]<=lane_poison[i];end
                                    4:begin high_valid[i][2]<=1;high_rd[i][2]<=destinations[i];high_data[i][2]<=values[i];high_poison[i][2]<=lane_poison[i];end
                                    default:begin
                                        r[destinations[i]]<=values[i];
                                        scalar_poison[destinations[i]]<=lane_poison[i];
                                    end
                                endcase
                            end
                        end
                        if(counter_write)lc<=counter_value;
                        if(V1_ROTATE && epilogue_write)ec<=epilogue_value;
                        if(V1_ROTATE && rotation_write)rrb<=rotation_value;
                        if(V1_ROTATE || V1_ASYNC || V1_DMA)issue_count<=issue_count+(wait_publish ? 64'd2 : 64'd1);
                        if(V1_HANDLER && tvec_write)tvec<=tvec_value;
                        if(V1_REPAIR && epc_write)saved_epc<=window_value[31:0];
                        if(V1_REPAIR && status_write)saved_tstatus<=window_value[1:0];
                        if(V1_REPAIR && select_write)begin
                            repair_selector<=window_value[9:0];
                            repair_selected<=1;
                        end
                        if(repair_issue)begin
                            case(saved_bank)
                                0:if(saved_index!=0)begin
                                    if(window_data_write)suspended_scalar[saved_index]<=window_value;
                                    suspended_scalar_poison[saved_index]<=window_poison_write && window_value[0];
                                end
                                2:if(saved_index!=0)suspended_predicates[saved_index[3:0]]<=window_value[0];
                                3:begin
                                    case(saved_index)
                                        8:suspended_lc<=window_value;
                                        9:suspended_ec<=window_value;
                                        10:suspended_rrb<=window_value[5:0];
                                        default:suspended_branch[saved_index[2:0]]<=window_value;
                                    endcase
                                end
                                default:begin end // Vector chunks use the vector bank's write process.
                            endcase
                        end
                        if(preparation_request)breg[preparation_register]<=preparation_address;
                        if(call_write)breg[0]<={32'b0,pc}+{60'b0,bundle_length};
                        for(i=1;i<16;i=i+1)
                            if(predicate_write_mask[i])predicates[i]<=next_predicates[i];
                        instruction_pc<=next_pc;cycle<=cycle+1;
                        bubble_count<=duration-1;halted<=stop_halt;
                    end
                end
            end else if(fault && pipeline_busy)cycle<=cycle+1;
        end
    end
    // Register SRAM output metadata independently of the physical RAM banks.
    genvar m,bank,f;
    for(m=0;m<2;m=m+1)begin:scalar_load_metadata
        always @(posedge clk) if(!reset && issue_fire && memory_active[m] && memory_load[m] && !vector_memory[m]) begin
            load_unsigned[m]<=memory_unsigned[m];load_suppressed[m]<=suppressed_load[m];
            load_retained[m]<=act_retained[m];
            if(act_retained[m])begin
                retained_data[m]<=r[memory_destination[m]];
                retained_poison[m]<=scalar_poison[memory_destination[m]];
            end
            load_width[m]<=memory_width[m];load_offset[m]<=memory_address[m][2:0];
            load_rd[m][1]<=memory_destination[m];
        end
    end
    assign load_raw[0]=memory_raw[0];
    assign load_raw[1]=memory_raw[1];

    generate if(V1_VECTOR)begin:vector_extension
        localparam integer ROW_BITS=$clog2(LOCAL_BYTES)-5;
        // A vector line occupies the same row across all four 64-bit banks.
        // Every bank serves both M lanes in parallel; no bank conflict stalls.
        reg [255:0] v [0:31], suspended_vector [0:31];
        reg [31:0] suspended_vector_poison;
        wire [1:0] saved_chunk=repair_selector[9:8];
        assign saved_vector_word=suspended_vector[saved_index[4:0]][saved_chunk*64 +:64];
        assign saved_vector_taint=suspended_vector_poison[saved_index[4:0]];
        wire [64:0] gather_address [0:1][0:7];
        wire [63:0] gather_raw [0:3][0:1][0:7];
        wire [255:0] gather_value [0:1];
        reg [3:0] gather_valid [0:1];
        reg [4:0] gather_rd [0:1][0:3];
        reg [255:0] gather_payload [0:1][0:2];
        wire [1:0] gather_faults, gather_overlaps;
        reg [31:0] poison;
        assign vector_poison=poison;
        wire [63:0] debug_bank [0:3];
        wire [255:0] vector_raw [0:1], vector_store_data [0:1];
        for(bank=0;bank<4;bank=bank+1)begin:banks
            reg [63:0] words [0:LOCAL_BYTES/32-1];
            wire [ROW_BITS-1:0] debug_row=debug_local_address[LOCAL_WORD_BITS-1:2];
            wire [ROW_BITS-1:0] dma_row[0:1],ordinary_row[0:1],cache_row[0:1];
            wire [7:0] dma_mask[0:1],ordinary_write_bytes[0:1],cache_mask[0:1];
            wire [63:0] dma_data[0:1],cache_data[0:1];
            for(genvar port=0;port<2;port=port+1)begin:port_map
                localparam integer PORT=bank+4*port;
                assign dma_row[port]=ROW_BITS'(dma_write_address[PORT*64 +:64]>>5);
                assign dma_mask[port]=dma_write_mask[PORT*8 +:8];
                assign dma_data[port]=dma_write_data[PORT*64 +:64];
                assign cache_row[port]=ROW_BITS'(cache_retire_addresses[port*64 +:64]>>5);
                wire word=cache_retire_store_bytes[port*4 +:4]==4'd4;
                wire high=cache_retire_addresses[port*64+2];
                assign cache_mask[port]=V1_CACHE && cache_retire_store[port] &&
                    cache_retire_addresses[port*64+3 +:2]==2'(bank) ?
                    (word ? (high ? 8'hf0 : 8'h0f) : 8'hff) : 8'b0;
                assign cache_data[port]=high ? cache_retire_values[port*64 +:64]<<32 :
                    cache_retire_values[port*64 +:64];
                if(V1_CACHE)begin:cache_store
                    for(genvar octet=0;octet<8;octet=octet+1)begin:bytes
                        always @(posedge clk)if(!reset && cache_mask[port][octet])
                            words[cache_row[port]][octet*8 +:8]<=cache_data[port][octet*8 +:8];
                    end
                end
            end
            if(V1_DMA)begin:dma_publication
                // The physical writes use dedicated service ports. Debug reads
                // retain the old bytes until publication. Same-edge M stores
                // occur after publication and win for their bytes.
                reg [63:0] before_dma[0:LOCAL_BYTES/32-1];
                wire [63:0] debug_word=words[debug_row];
                for(genvar port=0;port<2;port=port+1)begin:service
                    for(genvar byte_index=0;byte_index<8;byte_index=byte_index+1)begin:lanes
                        wire later_store=(ordinary_row[0]==dma_row[port] && ordinary_write_bytes[0][byte_index]) ||
                                         (ordinary_row[1]==dma_row[port] && ordinary_write_bytes[1][byte_index]);
                        always @(posedge clk)
                            if(dma_mask[port][byte_index] && !reset)begin
                                before_dma[dma_row[port]][byte_index*8 +:8]<=words[dma_row[port]][byte_index*8 +:8];
                                if(!later_store)words[dma_row[port]][byte_index*8 +:8]<=dma_data[port][byte_index*8 +:8];
                            end
                    end
                end
                for(genvar byte_index=0;byte_index<8;byte_index=byte_index+1)begin:debug_lanes
                    wire [63:0] address=(64'(debug_local_address)<<3)+64'(byte_index);
                    wire private_byte=dma_waiting && !dma_service_stage && !dma_publish && address>=dma_service_base &&
                        address<dma_service_address;
                    wire [7:0] publishing_byte=dma_publish && debug_row==dma_row[0] && dma_mask[0][byte_index] ?
                        dma_data[0][byte_index*8 +:8] :
                        dma_publish && debug_row==dma_row[1] && dma_mask[1][byte_index] ?
                        dma_data[1][byte_index*8 +:8] : debug_word[byte_index*8 +:8];
                    assign debug_bank[bank][byte_index*8 +:8]=debug_row==cache_row[1] && cache_mask[1][byte_index] ?
                        cache_data[1][byte_index*8 +:8] : debug_row==cache_row[0] && cache_mask[0][byte_index] ?
                        cache_data[0][byte_index*8 +:8] : private_byte ?
                        before_dma[debug_row][byte_index*8 +:8] : publishing_byte;
                end
            end else begin:ordinary_debug
                assign debug_bank[bank]=words[debug_row];
                wire unused_bank_arbitration = &{1'b0,ordinary_row[0],ordinary_row[1],
                    ordinary_write_bytes[0],ordinary_write_bytes[1],
                    dma_row[0],dma_row[1],dma_mask[0],dma_mask[1],dma_data[0],dma_data[1],
                    cache_row[0],cache_row[1],cache_mask[0],cache_mask[1],cache_data[0],cache_data[1]};
            end
            function automatic [71:0] dma_forwarding(input [ROW_BITS-1:0] row);
                reg first,second;
                begin
                    first=dma_publish && row==dma_row[0] && (|dma_mask[0]);
                    second=dma_publish && row==dma_row[1] && (|dma_mask[1]);
                    dma_forwarding={({8{first}} & dma_mask[0]) | ({8{second}} & dma_mask[1]),
                        first ? dma_data[0] : dma_data[1]};
                end
            endfunction
            function automatic [71:0] local_publication_forwarding(input [ROW_BITS-1:0] row);
                begin
                    local_publication_forwarding=dma_forwarding(row);
                    if(V1_CACHE)
                        for(integer port=0;port<2;port=port+1)
                            for(integer octet=0;octet<8;octet=octet+1)
                                if(row==cache_row[port] && cache_mask[port][octet])begin
                                    local_publication_forwarding[64+octet]=1;
                                    local_publication_forwarding[octet*8 +:8]=cache_data[port][octet*8 +:8];
                                end
                end
            endfunction
            if(V1_DMA_PUT)begin:outbound_reads
                for(genvar part=0;part<2;part=part+1)begin:rows
                    localparam integer WORD=bank+part*4;
                    wire [ROW_BITS-1:0] read_row=part==0 ? dma_read_low : dma_read_high;
                    reg [63:0] read_data,forwarded;
                    reg [7:0] mask;
                    always @(posedge clk)if(dma_read_words[WORD])begin
                        read_data<=words[read_row];
                        {mask,forwarded}<=local_publication_forwarding(read_row);
                    end
                    for(genvar octet=0;octet<8;octet=octet+1)begin:lanes
                        assign dma_read_word_data[WORD*64+octet*8 +:8]=mask[octet] ?
                            forwarded[octet*8 +:8] : read_data[octet*8 +:8];
                    end
                end
            end else begin:no_outbound_reads
                assign dma_read_word_data[bank*64 +:64]=0;
                assign dma_read_word_data[(bank+4)*64 +:64]=0;
            end
            if(V1_DMA_LIST)begin:list_read
                // An eight-byte descriptor can span two adjacent words but
                // never uses the same bank twice. Select one row per bank.
                wire low=dma_list_read_words[bank],high=dma_list_read_words[bank+4];
                wire [ROW_BITS-1:0] row=low ? dma_list_read_low : dma_list_read_high;
                reg [63:0] raw,forwarded;
                reg [7:0] mask;
                always @(posedge clk)if(low || high)begin
                    raw<=words[row];
                    {mask,forwarded}<=dma_forwarding(row);
                end
                wire [63:0] data;
                for(genvar octet=0;octet<8;octet=octet+1)begin:lanes
                    assign data[octet*8 +:8]=mask[octet] ? forwarded[octet*8 +:8] : raw[octet*8 +:8];
                end
                assign dma_list_word_data[bank*64 +:64]=data;
                assign dma_list_word_data[(bank+4)*64 +:64]=data;
            end else begin:no_list_read
                assign dma_list_word_data[bank*64 +:64]=0;
                assign dma_list_word_data[(bank+4)*64 +:64]=0;
            end
            always @(posedge clk) if(host_local_write && !reset && host_local_address[1:0]==2'(bank))
                words[host_local_address[$clog2(LOCAL_BYTES/8)-1:2]]<=host_local_data;
            if(V1_SSB)begin:commit_port
                always @(posedge clk) if(commit_write && commit_address[1:0]==2'(bank))
                    words[commit_address[LOCAL_WORD_BITS-1:2]]<=commit_data;
            end
            for(m=0;m<2;m=m+1)begin:compute
                reg [63:0] data;
                reg [64:0] forwarded;
                integer byte_lane;
                wire [ROW_BITS-1:0] row=ROW_BITS'(memory_address[m]>>5);
                wire selected=vector_memory[m] || memory_address[m][4:3]==2'(bank);
                wire [63:0] read_address=cache_read[m] ? cache_read_addresses[m*64 +:64] : memory_address[m];
                wire [ROW_BITS-1:0] read_row=ROW_BITS'(read_address>>5);
                wire read_word=!reset && (cache_read[m] ?
                    read_address[4:3]==2'(bank) : issue_fire && memory_active[m] && selected &&
                    memory_load[m] && !suppressed_load[m] && !act_retained[m]);
                wire [63:0] loaded_word;
                if(V1_DMA)begin:publication_bypass
                    // Capture retiring bytes on the read edge for read-first SRAM.
                    reg [7:0] mask;
                    reg [63:0] payload;
                    always @(posedge clk)if(read_word){mask,payload}<=local_publication_forwarding(read_row);
                    for(genvar byte_index=0;byte_index<8;byte_index=byte_index+1)begin:bytes
                        assign loaded_word[byte_index*8 +:8]=mask[byte_index] ?
                            payload[byte_index*8 +:8] : data[byte_index*8 +:8];
                    end
                end else begin:no_dma_bypass
                    assign loaded_word=data;
                end
                assign ordinary_row[m]=row;
                for(genvar byte_index=0;byte_index<8;byte_index=byte_index+1)begin:store_arbiter
                    assign ordinary_write_bytes[m][byte_index]=issue_fire && selected && memory_active[m] &&
                        memory_store[m] && !buffered_store[m] && (vector_memory[m] ||
                        (byte_index>=int'(memory_address[m][2:0]) &&
                         byte_index<int'(memory_address[m][2:0])+int'(memory_width[m])));
                end
                always @(posedge clk) if(read_word)data<=words[read_row];
                always @(posedge clk) if(!reset && issue_fire && memory_active[m] && selected)begin
                    if(memory_store[m] && !buffered_store[m])
                        for(byte_lane=0;byte_lane<8;byte_lane=byte_lane+1)
                            if(vector_memory[m])
                                words[row][byte_lane*8 +:8]<=vector_store_data[m][bank*64+byte_lane*8 +:8];
                            else if(byte_lane>=int'(memory_address[m][2:0]) &&
                                    byte_lane<int'(memory_address[m][2:0])+int'(memory_width[m]))
                                words[row][byte_lane*8 +:8]<=memory_store_data[m][(byte_lane-int'(memory_address[m][2:0]))*8 +:8];
                end
                always @(posedge clk)
                    if(!reset && issue_fire && memory_active[m] && selected && memory_load[m] &&
                       !suppressed_load[m] && !act_retained[m])
                        forwarded<=epoch_word({row,2'(bank)},handler_active ? 5'd0 : ssb_count,ssb_addresses,ssb_data);
                assign vector_raw[m][bank*64 +:64]=V1_SSB && forwarded[64] ? forwarded[63:0] : loaded_word;
                if(V1_BASE && !V1_DMA)begin:gather_ports
                    for(genvar lane_number=0;lane_number<8;lane_number=lane_number+1)begin:reads
                        reg [63:0] lane_data;
                        reg [64:0] forwarded_lane;
                        wire [ROW_BITS-1:0] lane_row=ROW_BITS'(gather_address[m][lane_number]>>5);
                        always @(posedge clk)
                            if(!reset && issue_fire && memory_active[m] && memory_gather[m] &&
                               gather_address[m][lane_number][4:3]==2'(bank))begin
                                lane_data<=words[lane_row];
                                forwarded_lane<=epoch_word({lane_row,2'(bank)},handler_active ? 5'd0 : ssb_count,ssb_addresses,ssb_data);
                            end
                        assign gather_raw[bank][m][lane_number]=V1_SSB && forwarded_lane[64] ?
                            forwarded_lane[63:0] : lane_data;
                    end
                end else begin:no_gather_ports
                    for(genvar lane_number=0;lane_number<8;lane_number=lane_number+1)begin:unused_lanes
                        assign gather_raw[bank][m][lane_number]=0;
                    end
                end
            end
        end
        assign debug_local_value=debug_local_ready ? debug_bank[debug_local_address[1:0]] : 64'b0;
        for(m=0;m<2;m=m+1)begin:scalar_read
            reg [1:0] selected_bank;
            always @(posedge clk)
                if(!reset && (cache_read[m] || (issue_fire && memory_active[m] && memory_load[m] && !vector_memory[m])))
                    selected_bank<=cache_read[m] ? cache_read_addresses[m*64+3 +:2] : memory_address[m][4:3];
            assign memory_raw[m]=vector_raw[m][selected_bank*64 +:64];
        end

        // Two F lanes in the typed-vector profile. Each latency has a
        // dedicated architectural writeback path alongside M and X.
        reg [1:0] valid [0:1];
        reg [4:0] destination [0:1][0:1];
        reg [255:0] load_value [0:1];
        wire [1:0] f_busy;
        assign debug_vector_value=read_suspended ? suspended_vector[debug_vector_register] : v[debug_vector_register];
        assign debug_vector_poison_select=read_suspended ?
            suspended_vector_poison[debug_vector_register] : poison[debug_vector_register];
        assign fp_busy=(|f_busy) || (|valid[0]) || (|valid[1]);
        assign gather_busy=(|gather_valid[0]) || (|gather_valid[1]);
        assign gather_fault=gather_faults;
        assign gather_overlap=|gather_overlaps;
        for(m=0;m<2;m=m+1)begin:lanes
            assign vector_store_data[m]=v[memory_destination[m][4:0]];
            if(V1_BASE && !V1_DMA)begin:gather_reads
                localparam integer OTHER=1-m;
                wire gather_issue=issue_fire && memory_active[m] && memory_gather[m];
                wire [255:0] offsets=v[physical_vector(memory_word[m][4:0],rrb[3:0])];
                wire [7:0] bad, overlap;
                localparam bit SECOND_SLOT=m==1;
                wire [7:0] failing=bad | (SECOND_SLOT ? overlap : 8'b0);
                reg [63:0] first_bad;
                for(genvar lane_number=0;lane_number<8;lane_number=lane_number+1)begin:reads
                    wire [64:0] address=gather_address[m][lane_number];
                    reg [2:0] bank_half;
                    wire [63:0] read_word=gather_raw[bank_half[2:1]][m][lane_number];
                    assign gather_address[m][lane_number]={1'b0,memory_address[m]}+
                        {33'b0,offsets[lane_number*32 +:32]};
                    assign bad[lane_number]=address[1:0]!=0 || address>65'(LOCAL_BYTES)-65'd4;
                    assign overlap[lane_number]=memory_store[OTHER] && memory_active[OTHER] &&
                        address<{1'b0,memory_address[OTHER]}+{59'b0,memory_width[OTHER]} &&
                        {1'b0,memory_address[OTHER]}<address+65'd4;
                    always @(posedge clk) if(!reset && gather_issue)bank_half<=address[4:2];
                    assign gather_value[m][lane_number*32 +:32]=bank_half[0] ? read_word[63:32] : read_word[31:0];
                end
                always @* begin
                    first_bad=0;
                    for(integer n=7;n>=0;n=n-1)
                        if(failing[n])first_bad=64'(gather_address[m][n]);
                end
                assign gather_faults[m]=memory_gather[m] && memory_active[m] && (|failing);
                assign gather_bad_address[m]=first_bad;
                assign gather_overlaps[m]=memory_gather[m] && memory_active[m] && (|overlap);
            end else begin:no_gather_reads
                assign gather_faults[m]=0;
                assign gather_bad_address[m]=0;
                assign gather_overlaps[m]=0;
                assign gather_value[m]=0;
                for(genvar lane_number=0;lane_number<8;lane_number=lane_number+1)begin:unused_lanes
                    assign gather_address[m][lane_number]=0;
                    wire unused_lane = &{1'b0,gather_address[m][lane_number],
                        gather_raw[0][m][lane_number],gather_raw[1][m][lane_number],
                        gather_raw[2][m][lane_number],gather_raw[3][m][lane_number]};
                end
            end
        end
        for(f=0;f<2;f=f+1)begin:f_slots_execution
            if(f==0 || V1_F)begin:enabled
                wire [5:0] f_ra=f_word[f][11:6], f_rb=f_word[f][5:0];
                wire [5:0] acc;
                wire [5:0] f_rd=f_word[f][17:12];
                wire [5:0] scalar_destination=physical_scalar(f_rd,rrb[4:0]);
                wire [4:0] vector_destination=physical_vector(f_rd[4:0],rrb[3:0]);
                assign f_scalar_destination[f]=scalar_destination;
                wire [63:0] scalar_a=f_ra==0 ? 64'b0 : issue_scalar[physical_scalar(f_ra,rrb[4:0])];
                wire [63:0] scalar_b=f_rb==0 ? 64'b0 : issue_scalar[physical_scalar(f_rb,rrb[4:0])];
                wire [63:0] scalar_c=acc==0 ? 64'b0 : issue_scalar[physical_scalar(acc,rrb[4:0])];
                strata_f_issue #(.TYPED_VECTORS(V1_F),.IEEE_FORMATS(V1_FP),.APPROXIMATIONS(V1_APPROX)) lane(
                    .clk(clk),.reset(reset),.launch_bundle(issue_fire),.present(f_present[f]),
                    .guard(issue_predicates[physical_predicate(f_word[f][27:24],rrb[2:0])]),.has_extension(f_has_extension[f]),
                    .instruction(f_word[f][23:0]),.descriptor(f_desc[f]),
                    .scalar_a(scalar_a),.scalar_b(scalar_b),.scalar_c(scalar_c),
                    .vector_a(v[physical_vector(f_ra[4:0],rrb[3:0])]),.vector_b(v[physical_vector(f_rb[4:0],rrb[3:0])]),.vector_c(v[physical_vector(acc[4:0],rrb[3:0])]),
                    .scalar_a_poison(issue_scalar_poison[physical_scalar(f_ra,rrb[4:0])]),
                    .scalar_b_poison(issue_scalar_poison[physical_scalar(f_rb,rrb[4:0])]),
                    .scalar_c_poison(issue_scalar_poison[physical_scalar(acc,rrb[4:0])]),
                    .vector_a_poison(poison[physical_vector(f_ra[4:0],rrb[3:0])]),
                    .vector_b_poison(poison[physical_vector(f_rb[4:0],rrb[3:0])]),
                    .vector_c_poison(poison[physical_vector(acc[4:0],rrb[3:0])]),
                    .scalar_destination_index(scalar_destination),.vector_destination_index(vector_destination),
                    .accumulator(acc),.invalid(f_invalid[f]),.busy(f_busy[f]),.scalar_issue(f_scalar_issue[f]),
                    .write_valid(f_write_valid[f]),.write_vector(f_write_vector[f]),.write_poison(f_write_poison[f]),
                    .write_register(f_write_register[f]),.write_data(f_write_data[f]));
            end else begin:disabled
                wire unused_slot = &{1'b0,f_word[f],f_desc[f],f_present[f],f_has_extension[f]};
                assign f_busy[f]=0;
                assign f_invalid[f]=0;
                assign f_write_valid[f]=0;
                assign f_write_vector[f]=0;
            assign f_write_poison[f]=0;
                assign f_scalar_destination[f]=0;
                assign f_scalar_issue[f]=0;
                assign f_write_register[f]=0;
                assign f_write_data[f]=0;
            end
        end
        wire aes_writeback, sha_writeback, aes_poison, sha_poison;
        wire [4:0] aes_wb_rd, sha_wb_rd;
        wire [255:0] aes_result, sha_result;
        if(V1_CRYPTO)begin:crypto_extension
            wire x_active=x_present && issue_predicates[physical_predicate(x_word[27:24],rrb[2:0])];
            wire x_launch=issue_fire && x_active;
            wire [5:0] op_x=x_word[23:18];
            wire [5:0] rd_x=x_word[17:12], ra_x=x_word[11:6], rb_x=x_word[5:0];
            wire [5:0] scalar_destination=physical_scalar(rd_x,rrb[4:0]);
            wire [4:0] vector_destination=physical_vector(rd_x[4:0],rrb[3:0]);
            assign x_scalar_issue=x_launch && rd_x!=0 && (op_x<=VARINT_E || op_x==VMATCHLEN);
            assign x_scalar_destination=scalar_destination;
            wire is_crc=op_x==CRC32C;
            wire crc_launch=x_launch && is_crc && rd_x!=0;
            wire aes_launch=x_launch && op_x>=AESENC && op_x<=AESDECLAST;
            reg [1:0] aes_valid, aes_taint;
            reg [4:0] aes_rd [0:1];

            wire [63:0] x_scalar_a=ra_x!=0 ? issue_scalar[physical_scalar(ra_x,rrb[4:0])] : 64'b0;
            wire [63:0] x_scalar_b=rb_x!=0 ? issue_scalar[physical_scalar(rb_x,rrb[4:0])] : 64'b0;
            wire [31:0] crc_result;
            strata_crc32c crc(.clk(clk),.enable(crc_launch),.state(x_scalar_a[31:0]),
                .data(x_scalar_b),.result(crc_result));

            wire [4:0] vector_a_index=physical_vector(ra_x[4:0],rrb[3:0]);
            wire [4:0] vector_b_index=physical_vector(rb_x[4:0],rrb[3:0]);
            wire [255:0] x_vector_a=v[vector_a_index], x_vector_b=v[vector_b_index];
            wire vector_use_poison=poison[vector_a_index] || poison[vector_b_index];
            wire scalar_use_poison=issue_scalar_poison[physical_scalar(ra_x,rrb[4:0])] ||
                (op_x!=VARINT_E && issue_scalar_poison[physical_scalar(rb_x,rrb[4:0])]);
            for(genvar block=0;block<2;block=block+1)begin:halves
                strata_aes_round round(.clk(clk),.enable(aes_launch),
                    .inverse(op_x[1]),.last(op_x[0]),
                    .state(x_vector_a[block*128 +:128]),.key(x_vector_b[block*128 +:128]),
                    .result(aes_result[block*128 +:128]));
            end
            assign aes_writeback=aes_valid[0];
            assign aes_wb_rd=aes_rd[0];
            assign aes_poison=aes_taint[0];
            always @(posedge clk)begin
                if(reset)aes_valid<=0;
                else begin
                    aes_valid<={aes_launch,aes_valid[1]};
                    aes_taint<={vector_use_poison,aes_taint[1]};
                    aes_rd[1]<=vector_destination;
                    aes_rd[0]<=aes_rd[1];
                end
            end

            // The latency-two scalar pipe shares a destination slot across
            // CRC, bit operations, and varints. The latency-three and -four
            // pipes publish independently, including at a common boundary.
            wire fast_launch, extended_busy;
            wire [63:0] integer_result;
            reg fast_valid, selected_crc, fast_poison;
            reg [5:0] fast_rd;
            reg [63:0] fast_value;
            assign x_busy=fast_valid || (|aes_valid) || extended_busy;
            assign x_wb2=fast_valid;
            assign x_wb2_rd=fast_rd;
            assign x_poison2=fast_poison;
            assign x_wb2_value=fast_poison ? 64'b0 : selected_crc ? {32'b0,crc_result} : fast_value;
            always @(posedge clk)begin
                if(reset)fast_valid<=0;
                else begin
                    fast_valid<=fast_launch;
                    if(fast_launch)begin
                        fast_rd<=scalar_destination;
                        selected_crc<=is_crc;
                        fast_value<=integer_result;
                        fast_poison<=scalar_use_poison;
                    end
                end
            end

            if(V1_X)begin:extended_x
                wire [67:0] decoded=leb128_decode({x_scalar_b[15:0],x_scalar_a});
                wire [3:0] encoded_length=leb128_encoded_length(x_scalar_a);
                wire [63:0] bit_result;
                strata_x_integer bits(.op(op_x[2:0]),.a(x_scalar_a),.b(x_scalar_b),.result(bit_result));
                assign integer_result=op_x==VARINT_D ? decoded[63:0] :
                    op_x==VARINT_E ? leb128_encode(x_scalar_a[55:0],encoded_length) : bit_result;
                assign parsing_fault=x_active && !scalar_use_poison && ((op_x==VARINT_D && decoded[67:64]==0) ||
                                                   (op_x==VARINT_E && encoded_length==0));
                assign fast_launch=x_launch && op_x<=VARINT_E && rd_x!=0;

                reg [5:0] match_length;
                integer byte_index;
                always @* begin
                    match_length=32;
                    for(byte_index=31;byte_index>=0;byte_index=byte_index-1)
                        if(x_vector_a[8*byte_index +:8]!=x_vector_b[8*byte_index +:8])
                            match_length=6'(byte_index);
                end
                reg [1:0] match_valid, match_poison;
                reg [5:0] match_rd [0:1], match_data [0:1];
                assign x_wb3=match_valid[0];
                assign x_wb3_rd=match_rd[0];
                assign x_poison3=match_poison[0];
                assign x_wb3_value=match_poison[0] ? 6'b0 : match_data[0];

                wire sha_launch=x_launch && (op_x==SHA256R || op_x==SHA256MSG);
                wire sha_schedule=op_x==SHA256MSG;
                strata_sha256 sha(.clk(clk),.enable(sha_launch),.schedule(sha_schedule),
                    .left(sha_schedule ? x_vector_a : v[vector_destination]),
                    .right(sha_schedule ? x_vector_b : x_vector_a),.result(sha_result));
                reg [2:0] sha_valid, sha_taint;
                reg [4:0] sha_rd [0:2];
                assign sha_writeback=sha_valid[0];
                assign sha_wb_rd=sha_rd[0];
                assign sha_poison=sha_taint[0];
                assign extended_busy=(|match_valid) || (|sha_valid);
                always @(posedge clk)begin
                    if(reset)begin match_valid<=0;sha_valid<=0;end
                    else begin
                        match_valid<={x_launch && op_x==VMATCHLEN && rd_x!=0,match_valid[1]};
                        match_poison<={vector_use_poison,match_poison[1]};
                        match_rd[1]<=scalar_destination;match_rd[0]<=match_rd[1];
                        match_data[1]<=match_length;match_data[0]<=match_data[1];
                        sha_valid<={sha_launch,sha_valid[2:1]};
                        sha_taint<={poison[vector_a_index] ||
                                    (sha_schedule ? poison[vector_b_index] : poison[vector_destination]),
                                    sha_taint[2:1]};
                        sha_rd[2]<=vector_destination;sha_rd[1]<=sha_rd[2];sha_rd[0]<=sha_rd[1];
                    end
                end
            end else begin:crc_and_aes_only
                wire unused_scalar_high = &{1'b0,x_scalar_a[63:32]};
                assign fast_launch=crc_launch;
                assign integer_result=0;
                assign parsing_fault=0;
                assign extended_busy=0;
                assign x_wb3=0;
                assign x_wb3_rd=0;
                assign x_wb3_value=0;
            assign x_poison3=0;
                assign sha_writeback=0;
                assign sha_wb_rd=0;
                assign sha_result=0;
                assign sha_poison=0;
            end
        end else begin:no_crypto
            assign x_busy=0;
            assign x_scalar_issue=0;
            assign x_scalar_destination=0;
            assign parsing_fault=0;
            assign x_wb2=0;
            assign x_wb2_rd=0;
            assign x_wb2_value=0;
            assign x_poison2=0;
            assign x_wb3=0;
            assign x_wb3_rd=0;
            assign x_wb3_value=0;
            assign x_poison3=0;
            assign aes_writeback=0;
            assign aes_wb_rd=0;
            assign aes_result=0;
            assign aes_poison=0;
            assign sha_writeback=0;
            assign sha_wb_rd=0;
            assign sha_result=0;
            assign sha_poison=0;
        end
        integer index,slot,vector_slot,vector_write;
        always @(posedge clk)begin
            if(reset)begin
                poison<=0;
                for(index=0;index<32;index=index+1)v[index]<=0;
                for(slot=0;slot<2;slot=slot+1)begin valid[slot]<=0;gather_valid[slot]<=0;end
            end else if(dispatch_handler)begin
                for(index=0;index<32;index=index+1)begin
                    suspended_vector[index]<=v[index];
                    v[index]<=0;
                end
                suspended_vector_poison<=poison;poison<=0;
            end else if(issue_fire && returning)begin
                for(index=0;index<32;index=index+1)v[index]<=suspended_vector[index];
                poison<=suspended_vector_poison;
            end else begin
                if(repair_issue && saved_bank==1)begin
                    if(window_data_write)suspended_vector[saved_index[4:0]][saved_chunk*64 +:64]<=window_value;
                    suspended_vector_poison[saved_index[4:0]]<=window_poison_write && window_value[0];
                end
                if(sha_writeback)begin v[sha_wb_rd]<=sha_poison ? 256'b0 : sha_result;poison[sha_wb_rd]<=sha_poison;end
                if(aes_writeback)begin v[aes_wb_rd]<=aes_poison ? 256'b0 : aes_result;poison[aes_wb_rd]<=aes_poison;end
                for(vector_slot=0;vector_slot<2;vector_slot=vector_slot+1)
                    for(vector_write=0;vector_write<5;vector_write=vector_write+1)
                        if(f_write_valid[vector_slot][vector_write] && f_write_vector[vector_slot][vector_write])begin
                            v[f_write_register[vector_slot][vector_write*6 +:5]]<=
                                f_write_data[vector_slot][vector_write*256 +:256];
                            poison[f_write_register[vector_slot][vector_write*6 +:5]]<=f_write_poison[vector_slot][vector_write];
                        end
                for(slot=0;slot<2;slot=slot+1)begin
                    if(valid[slot][0])begin
                        v[destination[slot][0]]<=load_value[slot];poison[destination[slot][0]]<=0;
                    end
                    if(V1_BASE && !V1_DMA)begin
                        // The first edge reads SRAM. The registered lane selectors
                        // assemble the snapshot on the following edge, then keep
                        // it separate from ordinary three-cycle load writeback.
                        gather_valid[slot]<={issue_fire && memory_active[slot] && memory_gather[slot],
                                             gather_valid[slot][3:1]};
                        gather_rd[slot][3]<=memory_destination[slot][4:0];
                        for(integer g=0;g<3;g=g+1)gather_rd[slot][g]<=gather_rd[slot][g+1];
                        if(gather_valid[slot][3])gather_payload[slot][2]<=gather_value[slot];
                        gather_payload[slot][1]<=gather_payload[slot][2];
                        gather_payload[slot][0]<=gather_payload[slot][1];
                        if(gather_valid[slot][0])begin
                            v[gather_rd[slot][0]]<=gather_payload[slot][0];poison[gather_rd[slot][0]]<=0;
                        end
                    end
                    valid[slot]<={issue_fire && memory_active[slot] && memory_load[slot] && vector_memory[slot],valid[slot][1]};
                    destination[slot][1]<=memory_destination[slot][4:0];
                    destination[slot][0]<=destination[slot][1];
                    if(valid[slot][1])load_value[slot]<=vector_raw[slot];
                end
            end
        end
    end else begin:scalar_local
        assign dma_read_word_data=0;
        assign dma_list_word_data=0;
        wire unused_debug_vector_register = &{1'b0,debug_vector_register};
        assign debug_vector_value=0;
        assign gather_busy=0;
        assign gather_fault=0;
        assign gather_bad_address[0]=0;
        assign gather_bad_address[1]=0;
        assign gather_overlap=0;
        assign vector_poison=0;
        assign debug_vector_poison_select=0;
        assign saved_vector_word=0;
        assign saved_vector_taint=0;
        assign fp_busy=0;
        assign x_busy=0;
            assign x_scalar_issue=0;
            assign x_scalar_destination=0;
        assign parsing_fault=0;
        assign x_wb2=0;
        assign x_wb2_rd=0;
        assign x_wb2_value=0;
            assign x_poison2=0;
        assign x_wb3=0;
        assign x_wb3_rd=0;
        assign x_wb3_value=0;
                assign x_poison3=0;
        wire unused_f_payload = &{1'b0,f_word[0],f_word[1],f_desc[0],f_desc[1],f_present,f_has_extension};
        assign f_invalid=0;
        for(f=0;f<2;f=f+1)begin:no_f_slots
            assign f_write_valid[f]=0;
            assign f_write_vector[f]=0;
            assign f_write_poison[f]=0;
                assign f_scalar_destination[f]=0;
                assign f_scalar_issue[f]=0;
            assign f_write_register[f]=0;
            assign f_write_data[f]=0;
        end
        reg [63:0] local_words [0:LOCAL_BYTES/8-1];
        integer lane_index,byte_lane;
        reg [63:0] data [0:1];
        assign debug_local_value=local_words[debug_local_address];
        assign memory_raw[0]=data[0];
        assign memory_raw[1]=data[1];
        always @(posedge clk)begin
            if(host_local_write && !reset)local_words[host_local_address]<=host_local_data;
            if(!reset && issue_fire)begin
                for(lane_index=0;lane_index<2;lane_index=lane_index+1)begin
                    if(memory_active[lane_index] && memory_load[lane_index])
                        data[lane_index]<=local_words[memory_address[lane_index][$clog2(LOCAL_BYTES)-1:3]];
                    if(memory_active[lane_index] && memory_store[lane_index])
                        for(byte_lane=0;byte_lane<8;byte_lane=byte_lane+1)
                            if(byte_lane>=int'(memory_address[lane_index][2:0]) &&
                               byte_lane<int'(memory_address[lane_index][2:0])+int'(memory_width[lane_index]))
                                local_words[memory_address[lane_index][$clog2(LOCAL_BYTES)-1:3]][byte_lane*8 +:8]
                                    <=memory_store_data[lane_index][(byte_lane-int'(memory_address[lane_index][2:0]))*8 +:8];
                end
            end
        end
    end endgenerate
endmodule
