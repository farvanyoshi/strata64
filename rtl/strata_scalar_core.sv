// Single-context fetched scalar core. Instruction reads are synchronous and
// banked 16 ways, so every <=12-syllable bundle can cross a 64-byte boundary.
// Host writes are accepted only while stopped. No external bus/OS is implied.
module strata_scalar_core #(
    parameter integer CODE_WORDS=32768,
    parameter integer LOCAL_BYTES=524288,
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
    parameter bit V1_IFETCH_ACTIVATE=0,
    parameter bit V1_CACHE=0
)(
    input wire clk,input wire reset,input wire start,
    input wire [31:0] program_words,
    input wire [31:0] handler_entry,handler_user_words,
    input wire [63:0] handler_stack_floor,handler_stack_top,
    input wire debug_suspended,
    output wire handler_active,
    output wire [15:0] debug_predicates,
    output wire [31:0] saved_fault_pc,
    output wire [4:0] saved_fault_cause,
    output wire saved_fault_address_valid,
    output wire [63:0] saved_fault_address,saved_fault_cycle,saved_ready_cycle,
    input wire trap_resume,input wire trap_register_write,input wire [5:0] trap_register,input wire [63:0] trap_value,
    output wire trap_ready,output wire [31:0] fault_pc,output wire [63:0] fault_cycle,output wire [4:0] fault_cause,
    output wire fault_address_valid,
    output wire [63:0] fault_address,fault_ready_cycle,
    input wire code_write,input wire [$clog2(CODE_WORDS)-1:0] code_address,input wire [31:0] code_data,
    input wire target_write,input wire [$clog2(CODE_WORDS)-1:0] target_address,input wire [31:0] target_data,
    input wire restart_write,input wire [$clog2(CODE_WORDS)-1:0] restart_word_address,
    input wire [31:0] restart_data,
    input wire [127:0] install_epoch,
    // Trusted host grant after Installer::activate_staged validation.
    input wire activate_begin,activate_commit,activate_cancel,activate_pristine_local,
    input wire [127:0] activate_expected_epoch,activate_epoch,
    input wire [63:0] activate_expected_cycle,
    input wire [31:0] activate_expected_limit,activate_entry,activate_limit,
    output wire activate_begun,activate_committed,activate_pending,
    output wire activate_code_accepted,activate_target_accepted,
    input wire activate_read,
    input wire [31:0] activate_read_address,
    output wire activate_read_valid,
    output wire [31:0] activate_read_data,
    input wire resume_grant,
    input wire [127:0] resume_grant_epoch,
    input wire [63:0] resume_grant_cycle,
    output wire [127:0] execution_epoch,
    output wire resume_request,
    output wire [31:0] resume_epc,resume_tvec,
    output wire [1:0] resume_tstatus,
    output wire [10:0] resume_selector,
    output wire [1:0] global_request_valid,
    output wire [7:0] global_request_tags,
    output wire [127:0] global_request_addresses,
    output wire [11:0] global_request_opcodes,
    output wire [127:0] global_request_operands,global_request_expected,
    output wire [255:0] global_request_generations,global_request_sequences,
    input wire global_response_valid,global_response_error,global_response_written,
    input wire [3:0] global_response_tag,
    input wire [127:0] global_response_epoch,global_response_generation,
    input wire [63:0] global_response_value,
    output wire global_response_accept,
    input wire timed_waits,
    input wire [63:0] async_wait_budget,dma_wait_budget,fence_wait_budget,
    output wire wait_publish,
    output wire [127:0] wait_sequence,
    output wire [5:0] wait_result_register,
    output wire [63:0] wait_result_value,
    output wire [3:0] external_fault_tag,
    output wire [127:0] external_fault_generation,
    output wire [15:0] global_irreversible,
    output wire dma_request,dma_request_tag,
    output wire [63:0] dma_source,dma_destination,dma_bytes,dma_rows,dma_row_bytes,dma_stride,
    output wire [127:0] dma_generation,dma_request_sequence,dma_active_generation,
    input wire dma_ingress,dma_ingress_tag,dma_response,dma_response_tag,dma_response_error,
    input wire [127:0] dma_ingress_epoch,dma_ingress_generation,dma_response_epoch,dma_response_generation,
    input wire [63:0] dma_ingress_offset,
    input wire [255:0] dma_ingress_data,
    output wire dma_ingress_accept,dma_response_accept,
    output wire dma_put,
    input wire dma_progress,dma_progress_tag,
    input wire [127:0] dma_progress_epoch,dma_progress_generation,
    input wire [63:0] dma_progress_confirmed,dma_response_confirmed,
    output wire dma_progress_accept,dma_offer_valid,dma_offer_tag,
    output wire [127:0] dma_offer_generation,dma_confirmed,dma_confirmed_blocks,
    output wire [63:0] dma_offer_address,dma_offer_offset,
    output wire [5:0] dma_offer_bytes,dma_commit_bytes,
    output wire [255:0] dma_offer_data,
    output wire dma_list,
    input wire dma_list_ack,dma_list_ack_tag,
    input wire [127:0] dma_list_ack_epoch,dma_list_ack_generation,
    input wire [63:0] dma_list_ack_index,
    output wire dma_list_ack_accept,dma_list_offer_valid,dma_list_offer_tag,dma_list_offer_bad,
    output wire [127:0] dma_list_offer_generation,
    output wire [63:0] dma_list_offer_index,dma_list_offer_address,
    output wire dma_copy,dma_copy_snapshot,dma_offer_copy,
    output wire [63:0] dma_offer_source,
    output wire dma_cache_fetch_valid,dma_cache_fetch_tag,
    output wire [127:0] dma_cache_fetch_generation,
    output wire [63:0] dma_cache_fetch_source,
    output wire [10:0] dma_cache_fetch_extent,
    output wire dma_ifetch,ifetch_write,ifetch_publish,ifetch_tag,
    output wire [63:0] ifetch_source,ifetch_base,ifetch_size,ifetch_address,
    output wire [5:0] ifetch_bytes,
    output wire [255:0] ifetch_data,
    input wire trap_counter_write,output wire [63:0] debug_counter,debug_epilogue,
    output wire [5:0] debug_rotation,
    input wire [6:0] debug_loop_index,output wire debug_loop_valid,
    output wire [31:0] debug_loop_pc,output wire [31:0] debug_loop_data,
    output reg loop_started,output reg loop_interval_valid,
    output reg [31:0] loop_begin,output reg [31:0] loop_end,
    output reg [63:0] loop_buffer_hits,
    input wire trap_branch_write,input wire [2:0] trap_branch_register,
    input wire [2:0] debug_branch_register,output wire [63:0] debug_branch_value,
    input wire [2:0] debug_preparation_register,input wire [3:0] debug_preparation_word,
    output wire debug_preparation_valid,output wire [31:0] debug_preparation_pc,
    output wire [2:0] debug_preparation_remaining,output wire [3:0] debug_preparation_length,
    output wire [31:0] debug_preparation_data,
    output reg [63:0] primary_fetches,output reg [63:0] preparation_fetches,
    input wire local_write,input wire [$clog2(LOCAL_BYTES/8)-1:0] local_address,input wire [63:0] local_data,
    input wire [63:0] cache_region_base,cache_region_bytes,
    output reg running,output wire halted,output wire fault,
    output wire [31:0] pc,output wire [63:0] cycle,
    output wire issue_valid,output wire pipeline_busy,
    input wire [5:0] debug_register,output wire [63:0] debug_value,
    output wire debug_scalar_poison,debug_vector_poison,
    input wire [4:0] debug_vector_register,output wire [255:0] debug_vector_value,
    input wire [$clog2(LOCAL_BYTES/8)-1:0] debug_local_address,output wire [63:0] debug_local_value,
    output wire debug_local_ready
);
    generate if(CODE_WORDS<32 || (CODE_WORDS & (CODE_WORDS-1))!=0 || LOCAL_BYTES<16 || (LOCAL_BYTES & (LOCAL_BYTES-1))!=0 ||
                (V1_VECTOR && (!V1_ENCODING || LOCAL_BYTES<64)) || (V1_CRYPTO && !V1_VECTOR) || (V1_X && !V1_CRYPTO) || (V1_F && !V1_X) || (V1_FP && !V1_F) || (V1_APPROX && !V1_FP) || (V1_BASE && !V1_APPROX) || (V1_ROTATE && !V1_BASE) || (V1_SSB && !V1_ROTATE) || (V1_POISON && !V1_SSB) || (V1_ACT && !V1_POISON) || (V1_TRAP && !V1_ACT) || (V1_HANDLER && !V1_TRAP) || (V1_REPAIR && !V1_HANDLER) || (V1_ERET && !V1_REPAIR) || (V1_ASYNC && (!V1_BASE || V1_ROTATE)) || (V1_DMA && (!V1_BASE || V1_ROTATE || V1_ASYNC)))begin:invalid_parameters
        initial $fatal(1,"CODE_WORDS and LOCAL_BYTES must be supported powers of two");
    end endgenerate
    localparam integer ROWS=CODE_WORDS/16;
    generate if(V1_IFETCH && (!V1_DMA_COPY || !V1_DMA_LIST || !V1_DMA_PUT || !V1_DMA))begin:invalid_staging_profile
        initial $fatal(1,"instruction staging requires the global-copy DMA profile");
    end endgenerate
    generate if(V1_CACHE && (!V1_DMA || !V1_DMA_PUT))begin:invalid_cache_profile
        initial $fatal(1,"software cache requires the V1 duplex DMA profile");
    end endgenerate
    wire [31:0] preview_pc;
    reg [3:0] length;
    reg [31:0] bank_read [0:15], preparation_read [0:15];
    reg [7:0] preparation_valid,buffer_valid;
    reg [31:0] target_pc [0:7];
    reg [2:0] preparation_remaining [0:7];
    reg [383:0] target_bundle [0:7];
    reg [3:0] target_length [0:7];
    reg response_valid;
    reg [2:0] response_register;
    reg [31:0] response_pc;
    reg handoff_valid;
    reg [31:0] handoff_pc;
    reg [383:0] handoff_bundle;
    reg [3:0] handoff_length;
    wire preparation_request,accepted_issue,cycle_advance,accepted_halt;
    wire counter_begin,counted_taken;
    wire [31:0] loop_read_data[0:15],loop_read_tag[0:15];
    wire [15:0] loop_read_valid;
    wire [31:0] loop_debug_data[0:15],loop_debug_tag[0:15];
    wire [15:0] loop_debug_valid;
    reg [383:0] loop_bundle;
    reg [3:0] loop_length;
    reg loop_hit;
    integer loop_scan;
    wire [31:0] selected_loop_begin=counted_taken?preview_pc:loop_begin;
    wire [31:0] selected_loop_end=counted_taken?(pc+{28'b0,length}):loop_end;
    assign debug_loop_valid=loop_debug_valid[debug_loop_index[3:0]];
    assign debug_loop_pc=debug_loop_valid?loop_debug_tag[debug_loop_index[3:0]]:0;
    assign debug_loop_data=debug_loop_valid?loop_debug_data[debug_loop_index[3:0]]:0;
    always @* begin
        loop_bundle=0;loop_length=0;
        loop_hit=!handler_active && (loop_interval_valid || counted_taken) && preview_pc>=selected_loop_begin;
        for(loop_scan=0;loop_scan<12;loop_scan=loop_scan+1)begin
            if(loop_length==0)begin
                if(preview_pc+32'(loop_scan)>=selected_loop_end || !loop_read_valid[(int'(preview_pc[3:0])+loop_scan)%16] ||
                   loop_read_tag[(int'(preview_pc[3:0])+loop_scan)%16]!=preview_pc+32'(loop_scan))loop_hit=0;
                loop_bundle[loop_scan*32 +:32]=loop_read_data[(int'(preview_pc[3:0])+loop_scan)%16];
                if(loop_read_data[(int'(preview_pc[3:0])+loop_scan)%16][31])loop_length=4'(loop_scan+1);
            end
        end
        if(loop_length==0)loop_hit=0;
    end
    wire [2:0] preparation_register,transfer_register;
    wire [63:0] preparation_address,transfer_address;
    wire [7:0] branch_invalidate;
    wire transfer_register_only,transfer_candidate;
    reg prepared_ready,prepared_token;
    reg [2:0] selected_preparation;
    integer lookup;
    always @* begin
        prepared_ready=0;prepared_token=0;selected_preparation=0;
        // Descending scan makes the lowest matching index win.
        for(lookup=7;lookup>=0;lookup=lookup-1)begin
            if(preparation_valid[lookup] && {32'b0,target_pc[lookup]}==transfer_address &&
               (!transfer_register_only || transfer_register==3'(lookup)))begin
                prepared_token=1;
                if(buffer_valid[lookup] && preparation_remaining[lookup]==0)begin
                    prepared_ready=1;selected_preparation=3'(lookup);
                end
            end
        end
    end
    wire fast_transfer=accepted_issue && transfer_candidate && prepared_ready && !handler_active;
    assign debug_preparation_valid=preparation_valid[debug_preparation_register];
    assign debug_preparation_pc=debug_preparation_valid?target_pc[debug_preparation_register]:0;
    assign debug_preparation_remaining=debug_preparation_valid?preparation_remaining[debug_preparation_register]:0;
    wire debug_buffer_ready=debug_preparation_valid && buffer_valid[debug_preparation_register] && debug_preparation_remaining==0;
    assign debug_preparation_length=debug_buffer_ready?target_length[debug_preparation_register]:0;
    assign debug_preparation_data=(debug_buffer_ready && debug_preparation_word<12)?target_bundle[debug_preparation_register][debug_preparation_word*32 +:32]:0;
    reg [31:0] fetch_pc, code_limit;
    reg [31:0] handler_pc, user_end;
    reg [63:0] trap_floor,trap_top;
    wire dispatch_handler;
    wire [7:0] saved_branch_invalidate;
    wire [31:0] dispatch_pc;
    wire [31:0] fetch_limit=V1_HANDLER && !handler_active && handler_pc!=0 ? user_end : code_limit;
    wire [31:0] fetch_start=handler_active ? handler_pc : 32'b0;
    reg [31:0] return_targets [0:CODE_WORDS/32-1];
    wire [63:0] return_address;
    localparam integer TA=($clog2(CODE_WORDS/32)>0)?$clog2(CODE_WORDS/32):1;
    wire [TA-1:0] return_word=TA'(return_address>>5);
    wire accepted_start,accepted_boot,boot_code_accepted,boot_target_accepted;
    wire [31:0] return_target_word;
    wire return_allowed=(return_address<{32'b0,fetch_limit}) && return_address>={32'b0,fetch_start} &&
        (return_address<64'(CODE_WORDS)) && return_target_word[return_address[4:0]];
    wire [127:0] append_epoch;
    wire [31:0] append_entry,append_limit;
    wire accepted_call,activate_read_accepted;
    wire [31:0] launch_entry=activate_committed ? append_entry : 32'b0;
    wire [31:0] launch_limit=activate_committed ? append_limit : program_words;
    wire host_code_accepted=boot_code_accepted || activate_code_accepted;
    assign accepted_start=accepted_boot || activate_committed;
    generate if(V1_IFETCH_ACTIVATE)begin:verified_append
        if(!V1_IFETCH || !V1_DMA || V1_HANDLER || V1_ASYNC)begin:unsupported_profile
            initial $fatal(1,"checked append requires the single-context V1 ifetch profile");
        end
        reg [31:0] target_shadow[0:CODE_WORDS/32-1];
        reg active_bank,saw_call,consumed_stage;
        reg [31:0] installed_entry;
        reg read_valid;
        reg [3:0] read_bank;
        // A stopped readback borrows the primary synchronous SRAM port.
        assign activate_read_accepted=!reset && !running && halted && !fault &&
            consumed_stage && !activate_pending && !activate_begin && !activate_commit &&
            !code_write && !target_write && activate_read &&
            activate_read_address>=code_limit && activate_read_address<32'(CODE_WORDS);
        assign activate_read_valid=read_valid;
        assign activate_read_data=read_valid ? bank_read[read_bank] : 32'b0;
        assign return_target_word=active_bank ? target_shadow[return_word] : return_targets[return_word];
        always @(posedge clk)begin
            read_valid<=activate_read_accepted;
            if(activate_read_accepted)read_bank<=activate_read_address[3:0];
            if(boot_target_accepted || (activate_target_accepted && active_bank))
                return_targets[TA'(target_address)]<=target_data;
            if(activate_target_accepted && !active_bank)
                target_shadow[TA'(target_address)]<=target_data;
            if(reset || accepted_start)begin
                installed_entry<=reset ? 32'b0 : launch_entry;
                active_bank<=!reset && activate_committed && !active_bank;
                saw_call<=0;
                consumed_stage<=0;
            end else begin
                if(accepted_call)saw_call<=1;
                if(ifetch_publish)consumed_stage<=1;
            end
        end
        strata_ifetch_append_guard #(.CODE_WORDS(CODE_WORDS)) append_guard(
            .clk(clk),.reset(reset),
            // A DMA profile accepts halt only on a quiet issue boundary.
            .eligible(!running && halted && !fault && !saw_call &&
                      consumed_stage && activate_pristine_local),
            .current_epoch(execution_epoch),.expected_epoch(activate_expected_epoch),.new_epoch(activate_epoch),
            .current_cycle(cycle),.expected_cycle(activate_expected_cycle),
            .current_entry(installed_entry),.current_limit(code_limit),.expected_limit(activate_expected_limit),
            .new_entry(activate_entry),.new_limit(activate_limit),
            .begin_append(activate_begin),.commit_append(activate_commit),.cancel_append(activate_cancel),
            .code_write(code_write),.target_write(target_write),
            .code_address(32'(code_address)),.target_address(32'(target_address)),
            .begin_accepted(activate_begun),.commit_accepted(activate_committed),
            .code_accepted(activate_code_accepted),.target_accepted(activate_target_accepted),
            .pending(activate_pending),.commit_epoch(append_epoch),.commit_entry(append_entry),
            .commit_limit(append_limit)
        );
    end else begin:no_verified_append
        assign return_target_word=return_targets[return_word];
        always @(posedge clk)
            if(boot_target_accepted)return_targets[TA'(target_address)]<=target_data;
        assign activate_begun=0;assign activate_committed=0;assign activate_pending=0;
        assign activate_code_accepted=0;assign activate_target_accepted=0;
        assign activate_read_accepted=0;assign activate_read_valid=0;assign activate_read_data=0;
        assign append_epoch=0;assign append_entry=0;assign append_limit=0;
        wire unused_append = &{1'b0,activate_begin,activate_commit,activate_cancel,
            activate_pristine_local,activate_expected_epoch,activate_epoch,activate_expected_cycle,
            activate_expected_limit,activate_entry,activate_limit,activate_read,accepted_call};
    end endgenerate
    wire [63:0] restart_address;
    wire restart_allowed;
    generate if(V1_REPAIR)begin:restart_geometry
        reg [31:0] bundle_starts [0:CODE_WORDS/32-1];
        wire [TA-1:0] lookup_word=TA'(restart_address>>5);
        assign restart_allowed=restart_address<{32'b0,code_limit} && restart_address<64'(CODE_WORDS) &&
            bundle_starts[lookup_word][restart_address[4:0]];
        always @(posedge clk)
            if(!reset && !running && !fault && !start && restart_write &&
               32'(restart_word_address)<CODE_WORDS/32)
                bundle_starts[TA'(restart_word_address)]<=restart_data;
    end else begin:no_restart_geometry
        assign restart_allowed=0;
        wire unused_restart = &{1'b0,restart_write,restart_word_address,restart_data,restart_address};
    end endgenerate
    wire engine_ready;
    reg [383:0] bundle;
    reg fetch_fault;
    integer k;
    generate if(V1_IFETCH)begin:verified_upload
        wire cold_upload=!V1_IFETCH_ACTIVATE || execution_epoch==0;
        strata_ifetch_load_guard #(.CODE_WORDS(CODE_WORDS)) guard(
            .clk(clk),.reset(reset),.running(running),.fault(fault),.start(start && cold_upload),
            .code_write(code_write && cold_upload),.target_write(target_write && cold_upload),.code_address(32'(code_address)),
            .target_address(32'(target_address)),.program_words(program_words),
            .install_epoch(install_epoch),.execution_epoch(execution_epoch),.accepted_start(accepted_boot),
            .accepted_code_write(boot_code_accepted),.accepted_target_write(boot_target_accepted)
        );
    end else begin:legacy_upload
        assign accepted_boot=start && !running;
        assign boot_code_accepted=!reset && !running && !fault && !start && code_write;
        assign boot_target_accepted=!reset && !running && !fault && !start && target_write &&
            32'(target_address)<CODE_WORDS/32;
    end endgenerate
    wire resume_approved;
    generate if(V1_ERET || V1_ASYNC || V1_DMA)begin:resume_epoch
        reg [127:0] current;
        always @(posedge clk)
            if(reset)current<=0;
            else if(accepted_start)current<=activate_committed ? append_epoch : install_epoch;
        assign execution_epoch=current;
        assign resume_approved=V1_ERET && resume_grant && current!=0 &&
            resume_grant_epoch==current && resume_grant_cycle==cycle;
    end else begin:no_resume_epoch
        assign execution_epoch=0;
        assign resume_approved=0;
        wire unused_grant = &{1'b0,install_epoch,append_epoch,resume_grant,resume_grant_epoch,resume_grant_cycle};
    end endgenerate
    wire host_repair_allowed=!V1_ERET && !V1_ASYNC && !V1_DMA && trap_ready && fault_cause!=5'd11;
    wire accepted_resume=trap_resume && host_repair_allowed;
    wire fault_drained=fault && !pipeline_busy && !dispatch_handler;
    // After a drain, this boundary still has an external-event phase.
    // A fault with no drain has already processed that phase at issue.
    assign trap_ready=fault_drained && (!(V1_DMA || V1_ASYNC) || !running || cycle==fault_cycle);
    assign fault_ready_cycle=trap_ready ? cycle : 64'b0;
    wire wait_prefetch;
    wire wait_timed;
    wire [63:0] async_wait_cycles,dma_wait_cycles,fence_wait_cycles;
    generate if(V1_ASYNC || V1_DMA)begin:wait_configuration
        reg mode_t;
        reg [63:0] async_cycles,dma_cycles,fence_cycles;
        always @(posedge clk)
            if(reset)begin mode_t<=0;async_cycles<=0;dma_cycles<=0;fence_cycles<=0;end
            else if(accepted_boot)begin
                mode_t<=timed_waits;async_cycles<=async_wait_budget;
                dma_cycles<=dma_wait_budget;fence_cycles<=fence_wait_budget;
            end
        assign wait_timed=mode_t;
        assign async_wait_cycles=async_cycles;assign dma_wait_cycles=dma_cycles;assign fence_wait_cycles=fence_cycles;
    end else begin:no_wait_configuration
        assign wait_timed=0;
        assign async_wait_cycles=0;assign dma_wait_cycles=0;assign fence_wait_cycles=0;
        wire unused_wait_config = &{1'b0,timed_waits,async_wait_budget,dma_wait_budget,fence_wait_budget};
    end endgenerate
    wire primary_issue=accepted_issue && !accepted_halt && !fast_transfer && !loop_hit;
    wire fetch_enable=accepted_start || accepted_resume || dispatch_handler || wait_prefetch ||
        primary_issue || activate_read_accepted;
    wire [31:0] requested_pc=accepted_start ? launch_entry :
        dispatch_handler ? dispatch_pc : accepted_resume ? pc :
        activate_read_accepted ? activate_read_address : preview_pc;
    localparam integer CODE_ROW_BITS=$clog2(ROWS);
    wire [15:0] stage_write;
    wire [16*CODE_ROW_BITS-1:0] stage_row;
    wire [511:0] stage_word;
    generate if(V1_IFETCH)begin:stage_ingress
        // Populate the inactive suffix without changing executable permissions
        // or resetting any of the instruction buffers.
        strata_ifetch_split #(.CODE_WORDS(CODE_WORDS)) split(
            .valid(ifetch_write && running && !reset && ifetch_address>={30'b0,code_limit,2'b0}),
            .address(ifetch_address),.count(ifetch_bytes),.data(ifetch_data),
            .write_valid(stage_write),.write_row(stage_row),.write_word(stage_word)
        );
    end else begin:no_stage_ingress
        assign stage_write=0;assign stage_row=0;assign stage_word=0;
    end endgenerate
    genvar bank;
    generate for(bank=0;bank<16;bank=bank+1)begin:banks
        // Each of the sixteen loop banks has eight full-PC-tagged words.
        reg [31:0] loop_words[0:7],loop_tags[0:7];
        reg [7:0] loop_valid;
        wire [2:0] loop_row;
        if(bank==15)begin:loop_last
            assign loop_row=preview_pc[6:4];
        end else begin:loop_other
            assign loop_row=preview_pc[6:4]+3'(preview_pc[3:0]>4'(bank));
        end
        wire [3:0] fill_offset=4'(bank)-pc[3:0];
        wire [31:0] fill_pc=pc+{28'b0,fill_offset};
        assign loop_read_data[bank]=loop_words[loop_row];
        assign loop_read_tag[bank]=loop_tags[loop_row];
        assign loop_read_valid[bank]=loop_valid[loop_row];
        assign loop_debug_data[bank]=loop_words[debug_loop_index[6:4]];
        assign loop_debug_tag[bank]=loop_tags[debug_loop_index[6:4]];
        assign loop_debug_valid[bank]=loop_valid[debug_loop_index[6:4]];
        always @(posedge clk)begin
            if(reset || accepted_start)loop_valid<=0;
            else if(accepted_issue && !handler_active && (loop_started || counter_begin) && fill_offset<length)begin
                loop_valid[fill_pc[6:4]]<=1;loop_tags[fill_pc[6:4]]<=fill_pc;
                loop_words[fill_pc[6:4]]<=bundle[fill_offset*32 +:32];
            end
        end
        reg [31:0] words [0:ROWS-1];
        wire [31:0] row,preparation_row;
        if(bank==15)begin:prep_last
            assign preparation_row=preparation_address[31:0]>>4;
        end else begin:prep_other
            assign preparation_row=(preparation_address[31:0]>>4)+(preparation_address[3:0]>4'(bank)?32'd1:32'd0);
        end
        if(bank==15)begin:last_bank
            assign row=(requested_pc>>4);
        end else begin:other_bank
            assign row=(requested_pc>>4)+(requested_pc[3:0]>=4'(bank+1)?32'd1:32'd0);
        end
        wire host_code_write=host_code_accepted && code_address[3:0]==4'(bank);
        wire [CODE_ROW_BITS-1:0] write_row=host_code_write ?
            code_address[$clog2(CODE_WORDS)-1:4] : stage_row[bank*CODE_ROW_BITS +:CODE_ROW_BITS];
        wire [31:0] write_word=host_code_write ? code_data : stage_word[bank*32 +:32];
        always @(posedge clk)begin
            if(host_code_write || stage_write[bank])words[write_row]<=write_word;
            // Independent synchronous read ports: preparation never arbitrates
            // with normal fetch. Host writes remain stopped-state only.
            if(preparation_request)begin
                if(preparation_address<64'(CODE_WORDS) && preparation_row<ROWS)preparation_read[bank]<=words[preparation_row[$clog2(ROWS)-1:0]];
                else preparation_read[bank]<=0;
            end
            if(fetch_enable)begin
                if(row<ROWS)bank_read[bank]<=words[row[$clog2(ROWS)-1:0]];
                else bank_read[bank]<=0;
            end
        end
    end endgenerate
    always @* begin
        bundle=0;length=0;fetch_fault=(code_limit==0 || code_limit>CODE_WORDS || fetch_pc<fetch_start);
        for(k=0;k<12;k=k+1)begin
            if(length==0)begin
                if(fetch_pc+32'(k)>=fetch_limit)fetch_fault=1;
                bundle[k*32 +:32]=bank_read[(int'(fetch_pc[3:0])+k)%16];
                if(bank_read[(int'(fetch_pc[3:0])+k)%16][31])length=4'(k+1);
            end
        end
        if(length==0 || fetch_pc!=pc)fetch_fault=1;
        if(handoff_valid && handoff_pc==pc)begin
            bundle=handoff_bundle;length=handoff_length;fetch_fault=length==0;
        end
    end
    reg [383:0] response_bundle;
    reg [3:0] response_length;
    integer response_word,state_index;
    always @* begin
        response_bundle=0;response_length=0;
        for(response_word=0;response_word<12;response_word=response_word+1)begin
            if(response_length==0)begin
                response_bundle[response_word*32 +:32]=preparation_read[(int'(response_pc[3:0])+response_word)%16];
                if(preparation_read[(int'(response_pc[3:0])+response_word)%16][31])response_length=4'(response_word+1);
            end
        end
    end
    always @(posedge clk)begin
        if(reset || accepted_start)begin
            preparation_valid<=0;buffer_valid<=0;response_valid<=0;handoff_valid<=0;
            primary_fetches<=reset?0:1;preparation_fetches<=0;loop_buffer_hits<=0;
            loop_started<=0;loop_interval_valid<=0;loop_begin<=0;loop_end<=0;
            handoff_pc<=0;handoff_bundle<=0;handoff_length<=0;response_register<=0;response_pc<=0;
            for(state_index=0;state_index<8;state_index=state_index+1)begin
                target_pc[state_index]<=0;target_bundle[state_index]<=0;target_length[state_index]<=0;preparation_remaining[state_index]<=0;
            end
        end else begin
            response_valid<=preparation_request;
            if(cycle_advance)begin
                for(state_index=0;state_index<8;state_index=state_index+1)
                    if(preparation_remaining[state_index]!=0)preparation_remaining[state_index]<=preparation_remaining[state_index]-1;
            end
            if(response_valid && preparation_valid[response_register] && target_pc[response_register]==response_pc)begin
                target_bundle[response_register]<=response_bundle;target_length[response_register]<=response_length;
                buffer_valid[response_register]<=response_length!=0;
            end
            if(accepted_issue)begin
                handoff_valid<=0;
                if(counter_begin && !handler_active)loop_started<=1;
                if(counted_taken && !handler_active)begin loop_interval_valid<=1;loop_begin<=preview_pc;loop_end<=pc+{28'b0,length};end
                if(!accepted_halt && !fast_transfer && loop_hit)begin
                    loop_buffer_hits<=loop_buffer_hits+1;handoff_valid<=1;handoff_pc<=preview_pc;
                    handoff_bundle<=loop_bundle;handoff_length<=loop_length;
                end
                if(fast_transfer)begin
                    // Capture before implicit call writes or same-bundle bset
                    // invalidate the source entry.
                    handoff_valid<=1;handoff_pc<=transfer_address[31:0];
                    handoff_bundle<=target_bundle[selected_preparation];handoff_length<=target_length[selected_preparation];
                end
                for(state_index=0;state_index<8;state_index=state_index+1)begin
                    if((!handler_active && branch_invalidate[state_index]) || saved_branch_invalidate[state_index])begin
                        preparation_valid[state_index]<=0;buffer_valid[state_index]<=0;end
                end
            end
            if(trap_branch_write && host_repair_allowed)begin preparation_valid[trap_branch_register]<=0;buffer_valid[trap_branch_register]<=0;end
            if(preparation_request)begin
                preparation_fetches<=preparation_fetches+1;
                preparation_valid[preparation_register]<=1;buffer_valid[preparation_register]<=0;
                target_pc[preparation_register]<=preparation_address[31:0];preparation_remaining[preparation_register]<=3;
                response_register<=preparation_register;response_pc<=preparation_address[31:0];
            end
            if(accepted_resume || dispatch_handler || wait_prefetch)handoff_valid<=0;
            if(accepted_resume || dispatch_handler || wait_publish || primary_issue)
                primary_fetches<=primary_fetches+64'(accepted_resume || dispatch_handler || wait_publish)+64'(primary_issue);
        end
    end
    assign issue_valid=running && engine_ready;
    always @(posedge clk)begin
        if(reset)begin
            running<=0;fetch_pc<=0;code_limit<=0;handler_pc<=0;user_end<=0;trap_floor<=0;trap_top<=0;
        end else if(accepted_start)begin
            running<=1;fetch_pc<=launch_entry;code_limit<=launch_limit;
            if(accepted_boot)begin
                handler_pc<=handler_entry;user_end<=handler_user_words;
                trap_floor<=handler_stack_floor;trap_top<=handler_stack_top;
            end
        end else if(dispatch_handler)begin running<=1;fetch_pc<=dispatch_pc;end
        else if(accepted_resume)begin running<=1;fetch_pc<=pc;end
        else begin
            if(fetch_enable && !activate_read_accepted)fetch_pc<=requested_pc;
            if(halted || fault_drained)running<=0;
        end
    end
    wire fabric_event_boundary=running && !halted && !trap_ready &&
        !reset && !accepted_start && execution_epoch!=0;
    wire dma_event_boundary=V1_DMA && fabric_event_boundary;
    wire dma_raw_offer,dma_raw_list_offer,dma_raw_cache_fetch;
    assign dma_offer_valid=dma_event_boundary && dma_raw_offer;
    assign dma_list_offer_valid=dma_event_boundary && dma_raw_list_offer;
    assign dma_cache_fetch_valid=dma_event_boundary && dma_raw_cache_fetch;
    wire [63:0] installed_cache_base,installed_cache_bytes;
    generate if(V1_CACHE)begin:cache_deployment
        reg [63:0] base,bytes;
        always @(posedge clk)begin
            if(reset)begin base<=0;bytes<=0;end
            else if(accepted_start)begin base<=cache_region_base;bytes<=cache_region_bytes;end
        end
        assign installed_cache_base=base;
        assign installed_cache_bytes=bytes;
    end else begin:no_cache_deployment
        assign installed_cache_base=0;
        assign installed_cache_bytes=0;
        wire unused_cache_range = &{1'b0,cache_region_base,cache_region_bytes};
    end endgenerate
    strata_scalar_issue #(.LOCAL_BYTES(LOCAL_BYTES),.CODE_WORDS(CODE_WORDS),.V1_ENCODING(V1_ENCODING),.V1_VECTOR(V1_VECTOR),.V1_CRYPTO(V1_CRYPTO),.V1_X(V1_X),.V1_F(V1_F),.V1_FP(V1_FP),.V1_APPROX(V1_APPROX),.V1_BASE(V1_BASE),.V1_ROTATE(V1_ROTATE),.V1_SSB(V1_SSB),.V1_POISON(V1_POISON),.V1_ACT(V1_ACT),.V1_TRAP(V1_TRAP),.V1_HANDLER(V1_HANDLER),.V1_REPAIR(V1_REPAIR),.V1_ERET(V1_ERET),.V1_ASYNC(V1_ASYNC),.V1_DMA(V1_DMA),.V1_DMA_PUT(V1_DMA_PUT),.V1_DMA_LIST(V1_DMA_LIST),.V1_DMA_COPY(V1_DMA_COPY),.V1_IFETCH(V1_IFETCH),.V1_CACHE(V1_CACHE)) engine(
        .handler_entry(handler_pc),.handler_stack_floor(trap_floor),.handler_stack_top(trap_top),
        .dispatch_handler(dispatch_handler),.dispatch_pc(dispatch_pc),.handler_active(handler_active),
        .user_program_words(user_end),.resume_approved(resume_approved),.resume_request(resume_request),
        .resume_epc(resume_epc),.resume_tvec(resume_tvec),.resume_tstatus(resume_tstatus),.resume_selector(resume_selector),
        .global_request_valid(global_request_valid),.global_request_tags(global_request_tags),
        .global_request_addresses(global_request_addresses),.global_request_generations(global_request_generations),
        .global_request_opcodes(global_request_opcodes),.global_request_operands(global_request_operands),
        .global_request_expected(global_request_expected),
        .global_request_sequences(global_request_sequences),
        .global_response_valid(V1_ASYNC && fabric_event_boundary && global_response_valid &&
            global_response_epoch==execution_epoch),
        .global_response_tag(global_response_tag),.global_response_generation(global_response_generation),
        .global_response_error(global_response_error),.global_response_written(global_response_written),
        .global_response_value(global_response_value),
        .global_response_accept(global_response_accept),.wait_prefetch(wait_prefetch),.wait_publish(wait_publish),
        .wait_timed(wait_timed),.async_wait_cycles(async_wait_cycles),.dma_wait_cycles(dma_wait_cycles),
        .fence_wait_cycles(fence_wait_cycles),
        .wait_sequence(wait_sequence),.wait_result_register(wait_result_register),.wait_result_value(wait_result_value),
        .external_fault_tag(external_fault_tag),.external_fault_generation(external_fault_generation),
        .global_irreversible(global_irreversible),
        .dma_request(dma_request),.dma_request_tag(dma_request_tag),.dma_source(dma_source),
        .dma_destination(dma_destination),.dma_bytes(dma_bytes),.dma_generation(dma_generation),
        .dma_rows(dma_rows),.dma_row_bytes(dma_row_bytes),.dma_stride(dma_stride),
        .dma_request_sequence(dma_request_sequence),.dma_active_generation(dma_active_generation),
        .dma_ingress(dma_event_boundary && dma_ingress && dma_ingress_epoch==execution_epoch),
        .dma_response(dma_event_boundary && dma_response && dma_response_epoch==execution_epoch),
        .dma_ingress_tag(dma_ingress_tag),.dma_response_tag(dma_response_tag),
        .dma_response_error(dma_response_error),.dma_ingress_generation(dma_ingress_generation),
        .dma_response_generation(dma_response_generation),.dma_ingress_offset(dma_ingress_offset),
        .dma_ingress_data(dma_ingress_data),.dma_ingress_accept(dma_ingress_accept),.dma_response_accept(dma_response_accept),
        .dma_put(dma_put),.dma_progress(dma_event_boundary && dma_progress && dma_progress_epoch==execution_epoch),
        .dma_progress_tag(dma_progress_tag),.dma_progress_generation(dma_progress_generation),
        .dma_progress_confirmed(dma_progress_confirmed),.dma_response_confirmed(dma_response_confirmed),
        .dma_progress_accept(dma_progress_accept),.dma_offer_valid(dma_raw_offer),.dma_offer_tag(dma_offer_tag),
        .dma_offer_generation(dma_offer_generation),.dma_offer_address(dma_offer_address),
        .dma_offer_offset(dma_offer_offset),.dma_offer_bytes(dma_offer_bytes),.dma_offer_data(dma_offer_data),
        .dma_commit_bytes(dma_commit_bytes),.dma_confirmed(dma_confirmed),.dma_confirmed_blocks(dma_confirmed_blocks),
        .dma_list(dma_list),
        .dma_list_ack(dma_event_boundary && dma_list_ack && dma_list_ack_epoch==execution_epoch),
        .dma_list_ack_tag(dma_list_ack_tag),.dma_list_ack_generation(dma_list_ack_generation),
        .dma_list_ack_index(dma_list_ack_index),.dma_list_ack_accept(dma_list_ack_accept),
        .dma_list_offer_valid(dma_raw_list_offer),.dma_list_offer_tag(dma_list_offer_tag),
        .dma_list_offer_bad(dma_list_offer_bad),.dma_list_offer_generation(dma_list_offer_generation),
        .dma_list_offer_index(dma_list_offer_index),.dma_list_offer_address(dma_list_offer_address),
        .dma_copy(dma_copy),.dma_copy_snapshot(dma_copy_snapshot),
        .dma_offer_copy(dma_offer_copy),.dma_offer_source(dma_offer_source),
        .dma_cache_fetch_valid(dma_raw_cache_fetch),.dma_cache_fetch_tag(dma_cache_fetch_tag),
        .dma_cache_fetch_generation(dma_cache_fetch_generation),.dma_cache_fetch_source(dma_cache_fetch_source),
        .dma_cache_fetch_extent(dma_cache_fetch_extent),
        .dma_ifetch(dma_ifetch),.ifetch_write(ifetch_write),.ifetch_publish(ifetch_publish),.ifetch_tag(ifetch_tag),
        .ifetch_source(ifetch_source),.ifetch_base(ifetch_base),.ifetch_size(ifetch_size),.ifetch_address(ifetch_address),
        .ifetch_bytes(ifetch_bytes),.ifetch_data(ifetch_data),
        .debug_suspended(debug_suspended),.debug_predicates(debug_predicates),
        .saved_branch_invalidate(saved_branch_invalidate),
        .restart_allowed(restart_allowed),.restart_address(restart_address),
        .saved_fault_pc(saved_fault_pc),.saved_fault_cause(saved_fault_cause),
        .saved_fault_address_valid(saved_fault_address_valid),.saved_fault_address(saved_fault_address),
        .saved_fault_cycle(saved_fault_cycle),.saved_ready_cycle(saved_ready_cycle),
        .trap_resume(accepted_resume),.trap_register_write(trap_register_write && host_repair_allowed),.trap_register(trap_register),.trap_value(trap_value),
        .trap_branch_write(trap_branch_write && host_repair_allowed),.trap_branch_register(trap_branch_register),
        .trap_counter_write(trap_counter_write && host_repair_allowed),.debug_counter(debug_counter),.debug_epilogue(debug_epilogue),.debug_rotation(debug_rotation),
        .counter_begin(counter_begin),.counted_taken(counted_taken),
        .prepared_ready(prepared_ready && !handler_active),.prepared_token(prepared_token && !handler_active),
        .transfer_address(transfer_address),.transfer_register(transfer_register),.transfer_register_only(transfer_register_only),.transfer_candidate(transfer_candidate),
        .preparation_request(preparation_request),.preparation_register(preparation_register),.preparation_address(preparation_address),.branch_invalidate(branch_invalidate),
        .accepted_issue(accepted_issue),.cycle_advance(cycle_advance),.accepted_halt(accepted_halt),
        .program_words(code_limit),.return_allowed(return_allowed),.return_address(return_address),
        .debug_branch_register(debug_branch_register),.debug_branch_value(debug_branch_value),
        .fault_pc(fault_pc),.fault_cycle(fault_cycle),.fault_cause(fault_cause),
        .fault_address_valid(fault_address_valid),.fault_address(fault_address),
        .clk(clk),.reset(reset || accepted_start),.startup_boundary(!reset && accepted_start),
        .bootstrap_pc(reset ? 32'b0 : launch_entry),.accepted_call(accepted_call),
        .bundle_valid(running),.bundle_fault(fetch_fault),
        .host_local_write(local_write && !running && !start && (!fault || host_repair_allowed) &&
                          (!V1_IFETCH_ACTIVATE || execution_epoch==0)),.host_local_address(local_address),.host_local_data(local_data),
        .cache_region_base(installed_cache_base),.cache_region_bytes(installed_cache_bytes),
        .debug_local_address(debug_local_address),.debug_local_value(debug_local_value),.debug_local_ready(debug_local_ready),
        .preview_pc(preview_pc),.pipeline_busy(pipeline_busy),
        .bundle_words(bundle),.bundle_length(length),.issue_ready(engine_ready),.pc(pc),.cycle(cycle),.halted(halted),.fault(fault),
        .debug_register(debug_register),.debug_value(debug_value),
        .debug_scalar_poison(debug_scalar_poison),.debug_vector_poison(debug_vector_poison),
        .debug_vector_register(debug_vector_register),.debug_vector_value(debug_vector_value)
    );
endmodule
