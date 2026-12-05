module tb_scalar_core #(parameter integer CODE_WORDS=1024,parameter integer LOCAL_BYTES=1024,parameter integer TRAP_BRANCH=0,parameter integer TRAP_COUNTER=0,parameter integer TRAP_REGISTER=3,parameter [63:0] TRAP_VALUE=0,parameter bit V1_ENCODING=0,parameter bit V1_VECTOR=0,parameter bit V1_CRYPTO=0,parameter bit V1_X=0,parameter bit V1_F=0,parameter bit V1_FP=0,parameter bit V1_APPROX=0,parameter bit V1_BASE=0,parameter bit V1_ROTATE=0,parameter bit V1_SSB=0,parameter bit V1_POISON=0,parameter bit V1_ACT=0,parameter bit V1_TRAP=0,parameter bit V1_HANDLER=0,parameter bit V1_REPAIR=0,parameter bit V1_ERET=0,parameter bit V1_ASYNC=0,parameter bit V1_DMA=0,parameter bit V1_DMA_PUT=0,parameter bit V1_DMA_LIST=0,parameter bit V1_DMA_COPY=0,parameter bit V1_IFETCH=0,parameter bit V1_IFETCH_ACTIVATE=0,parameter bit V1_CACHE=0);
    localparam integer CA=$clog2(CODE_WORDS),LA=$clog2(LOCAL_BYTES/8);
    reg activate_begin=0,activate_commit=0,activate_cancel=0,activate_pristine_local=0;
    reg [127:0] activate_expected_epoch=0,activate_epoch=0;
    reg [63:0] activate_expected_cycle=0;
    reg [31:0] activate_expected_limit=0,activate_entry=0,activate_limit=0;
    wire activate_begun,activate_committed,activate_pending,activate_code_accepted,activate_target_accepted;
    reg activate_read=0;
    reg [31:0] activate_read_address=0;
    wire activate_read_valid;
    wire [31:0] activate_read_data;
    reg trap_resume=0,trap_register_write=0,trap_counter_repair=0;
    reg target_write=0;reg [CA-1:0] target_address=0;reg [31:0] target_data=0;
    reg [2:0] debug_branch_register=0;wire [63:0] debug_branch_value;
    reg [3:0] debug_preparation_word=0;
    wire debug_preparation_valid;
    wire [31:0] debug_preparation_pc,debug_preparation_data;
    wire [2:0] debug_preparation_remaining;
    wire [3:0] debug_preparation_length;
    wire [63:0] primary_fetches,preparation_fetches;
    integer control_word_index;
    reg [6:0] debug_loop_index=0;
    wire debug_loop_valid,loop_started,loop_interval_valid;
    wire [31:0] debug_loop_pc,debug_loop_data,loop_begin,loop_end;
    wire [63:0] debug_counter,loop_buffer_hits;
    wire trap_ready;wire [31:0] fault_pc;wire [63:0] fault_cycle;wire [4:0] fault_cause;
    wire fault_address_valid;wire [63:0] fault_address,fault_ready_cycle;
    reg clk=0,reset=1,start=0,code_write=0,local_write=0;
    reg [31:0] program_words=0,code_data=0;
    reg [CA-1:0] code_address=0;
    reg [LA-1:0] local_address=0,debug_local_address=0;
    reg [63:0] local_data=0;
    reg [63:0] cache_region_base=0,cache_region_bytes=0;
    reg [5:0] debug_register=0;
    reg [4:0] debug_vector_register=0;
    wire [255:0] debug_vector_value;
    wire running,halted,fault,issue_valid,pipeline_busy;
    wire [31:0] pc;
    wire [63:0] cycle,debug_value,debug_local_value;
    wire [63:0] debug_epilogue;
    wire [5:0] debug_rotation;
    wire debug_local_ready,debug_scalar_poison,debug_vector_poison,handler_active;
    wire [15:0] debug_predicates;
    wire [31:0] saved_fault_pc;
    wire [4:0] saved_fault_cause;
    wire saved_fault_address_valid;
    wire [63:0] saved_fault_address,saved_fault_cycle,saved_ready_cycle;
    reg restart_write=0;
    reg [CA-1:0] restart_word_address=0;
    reg [31:0] restart_data=0;
    localparam integer HOST_INPUT=32'h80000000;
    reg [127:0] install_epoch=0,resume_grant_epoch=0;
    reg resume_grant=0;
    reg [63:0] resume_grant_cycle=0;
    wire [127:0] execution_epoch;
    wire resume_request;
    wire [31:0] resume_epc,resume_tvec;
    wire [1:0] resume_tstatus;
    wire [10:0] resume_selector;
    wire [1:0] global_request_valid;
    wire [7:0] global_request_tags;
    wire [127:0] global_request_addresses;
    wire [255:0] global_request_generations,global_request_sequences;
    reg global_response_valid=0,global_response_error=0,global_response_written=0;
    wire [11:0] global_request_opcodes;
    wire [127:0] global_request_operands,global_request_expected;
    wire [15:0] global_irreversible;
    reg [3:0] global_response_tag=0;
    reg [127:0] global_response_epoch=0,global_response_generation=0;
    reg [63:0] global_response_value=0,response_cycle=0;
    wire global_response_accept;
    wire wait_publish;
    wire [127:0] wait_sequence,external_fault_generation;
    wire [5:0] wait_result_register;
    wire [63:0] wait_result_value;
    wire [3:0] external_fault_tag;
    integer event_file=0,event_ready=0,event_accept=0;
    reg timed_waits=0;
    wire dma_request,dma_request_tag,dma_ingress_accept,dma_response_accept;
    wire [63:0] dma_source,dma_destination,dma_bytes,dma_rows,dma_row_bytes,dma_stride;
    wire [127:0] dma_generation,dma_request_sequence,dma_active_generation;
    wire dma_put,dma_progress_accept,dma_offer_valid,dma_offer_tag;
    wire [127:0] dma_offer_generation,dma_confirmed,dma_confirmed_blocks;
    wire [63:0] dma_offer_address,dma_offer_offset;
    wire [5:0] dma_offer_bytes,dma_commit_bytes;
    wire [255:0] dma_offer_data;
    wire dma_copy,dma_copy_snapshot,dma_offer_copy;
    wire [63:0] dma_offer_source;
    wire dma_cache_fetch_valid,dma_cache_fetch_tag;
    wire [127:0] dma_cache_fetch_generation;
    wire [63:0] dma_cache_fetch_source;
    wire [10:0] dma_cache_fetch_extent;
    wire dma_list,dma_list_ack_accept,dma_list_offer_valid,dma_list_offer_tag,dma_list_offer_bad;
    wire [127:0] dma_list_offer_generation;
    wire [63:0] dma_list_offer_index,dma_list_offer_address;
    reg dma_progress=0;
    reg dma_ingress=0,dma_response=0,dma_error=0,dma_event_tag=0;
    reg [127:0] dma_event_epoch=0,dma_event_generation=0;
    reg [63:0] dma_event_cycle=0,dma_event_offset=0;
    reg [255:0] dma_event_data=0;
    wire dma_ifetch,ifetch_write,ifetch_publish,ifetch_tag;
    wire [63:0] ifetch_source,ifetch_base,ifetch_size,ifetch_address;
    wire [5:0] ifetch_bytes;
    wire [255:0] ifetch_data;
    integer dma_file=0,dma_event=0,dma_ingress_event=0,dma_reply_event=0,
        dma_expect_ingress=0,dma_expect_reply=0;
    reg [63:0] probe_word,probe_expected;
    integer probe_dma=0;
    reg [63:0] async_wait_budget=0,dma_wait_budget=0,fence_wait_budget=0;
    reg [63:0] hidden_wait_original;
    reg debug_suspended=0;
    reg [31:0] handler_entry=0,handler_user_words=0;
    reg [63:0] handler_stack_floor=0,handler_stack_top=0;
    integer fd,rc,n,i,expect_fault,done,inject_write,inject_start,repair,repair_mode,restart_once;
    integer append_once;
    reg [31:0] word;
    strata_scalar_core #(.CODE_WORDS(CODE_WORDS),.LOCAL_BYTES(LOCAL_BYTES),.V1_ENCODING(V1_ENCODING),.V1_VECTOR(V1_VECTOR),.V1_CRYPTO(V1_CRYPTO),.V1_X(V1_X),.V1_F(V1_F),.V1_FP(V1_FP),.V1_APPROX(V1_APPROX),.V1_BASE(V1_BASE),.V1_ROTATE(V1_ROTATE),.V1_SSB(V1_SSB),.V1_POISON(V1_POISON),.V1_ACT(V1_ACT),.V1_TRAP(V1_TRAP),.V1_HANDLER(V1_HANDLER),.V1_REPAIR(V1_REPAIR),.V1_ERET(V1_ERET),.V1_ASYNC(V1_ASYNC),.V1_DMA(V1_DMA),.V1_DMA_PUT(V1_DMA_PUT),.V1_DMA_LIST(V1_DMA_LIST),.V1_DMA_COPY(V1_DMA_COPY),.V1_IFETCH(V1_IFETCH),.V1_IFETCH_ACTIVATE(V1_IFETCH_ACTIVATE),.V1_CACHE(V1_CACHE)) dut(
        .trap_resume(trap_resume),.trap_register_write(trap_register_write && TRAP_BRANCH==0 && TRAP_COUNTER==0),.trap_register(6'(TRAP_REGISTER)),.trap_value(TRAP_VALUE),
        .target_write(target_write),.target_address(target_address),.target_data(target_data),
        .restart_write(restart_write),.restart_word_address(restart_word_address),.restart_data(restart_data),
        .install_epoch(install_epoch),.resume_grant(resume_grant),
        .activate_begin(activate_begin),.activate_commit(activate_commit),.activate_cancel(activate_cancel),
        .activate_pristine_local(activate_pristine_local),.activate_expected_epoch(activate_expected_epoch),
        .activate_epoch(activate_epoch),.activate_expected_cycle(activate_expected_cycle),
        .activate_expected_limit(activate_expected_limit),.activate_entry(activate_entry),.activate_limit(activate_limit),
        .activate_begun(activate_begun),.activate_committed(activate_committed),.activate_pending(activate_pending),
        .activate_code_accepted(activate_code_accepted),.activate_target_accepted(activate_target_accepted),
        .activate_read(activate_read),.activate_read_address(activate_read_address),
        .activate_read_valid(activate_read_valid),.activate_read_data(activate_read_data),
        .resume_grant_epoch(resume_grant_epoch),.resume_grant_cycle(resume_grant_cycle),
        .execution_epoch(execution_epoch),.resume_request(resume_request),
        .resume_epc(resume_epc),.resume_tvec(resume_tvec),.resume_tstatus(resume_tstatus),
        .resume_selector(resume_selector),
        .global_request_valid(global_request_valid),.global_request_tags(global_request_tags),
        .global_request_addresses(global_request_addresses),.global_request_generations(global_request_generations),
        .global_request_opcodes(global_request_opcodes),.global_request_operands(global_request_operands),
        .global_request_expected(global_request_expected),
        .global_request_sequences(global_request_sequences),.global_response_valid(global_response_valid),
        .global_response_tag(global_response_tag),.global_response_generation(global_response_generation),
        .global_response_epoch(global_response_epoch),.global_response_error(global_response_error),
        .global_response_value(global_response_value),.global_response_accept(global_response_accept),
        .global_response_written(global_response_written),.global_irreversible(global_irreversible),
        .timed_waits(timed_waits),.async_wait_budget(async_wait_budget),.dma_wait_budget(dma_wait_budget),
        .fence_wait_budget(fence_wait_budget),
        .wait_publish(wait_publish),.wait_sequence(wait_sequence),.wait_result_register(wait_result_register),
        .wait_result_value(wait_result_value),.external_fault_tag(external_fault_tag),
        .external_fault_generation(external_fault_generation),
        .dma_request(dma_request),.dma_request_tag(dma_request_tag),.dma_source(dma_source),
        .dma_destination(dma_destination),.dma_bytes(dma_bytes),.dma_generation(dma_generation),
        .dma_rows(dma_rows),.dma_row_bytes(dma_row_bytes),.dma_stride(dma_stride),
        .dma_request_sequence(dma_request_sequence),.dma_active_generation(dma_active_generation),
        .dma_ingress(dma_ingress),.dma_response(dma_response),.dma_response_error(dma_error),
        .dma_ingress_tag(dma_event_tag),.dma_response_tag(dma_event_tag),
        .dma_ingress_epoch(dma_event_epoch),.dma_ingress_generation(dma_event_generation),
        .dma_response_epoch(dma_event_epoch),.dma_response_generation(dma_event_generation),
        .dma_ingress_offset(dma_event_offset),.dma_ingress_data(dma_event_data),
        .dma_ingress_accept(dma_ingress_accept),.dma_response_accept(dma_response_accept),
        .dma_put(dma_put),.dma_progress(dma_progress),.dma_progress_tag(dma_event_tag),
        .dma_progress_epoch(dma_event_epoch),.dma_progress_generation(dma_event_generation),
        .dma_progress_confirmed(dma_event_offset),.dma_response_confirmed(dma_event_data[63:0]),
        .dma_progress_accept(dma_progress_accept),.dma_offer_valid(dma_offer_valid),.dma_offer_tag(dma_offer_tag),
        .dma_offer_generation(dma_offer_generation),.dma_offer_address(dma_offer_address),
        .dma_offer_offset(dma_offer_offset),.dma_offer_bytes(dma_offer_bytes),.dma_offer_data(dma_offer_data),
        .dma_commit_bytes(dma_commit_bytes),.dma_confirmed(dma_confirmed),.dma_confirmed_blocks(dma_confirmed_blocks),
        .dma_list(dma_list),.dma_list_ack(V1_DMA_LIST && dma_list_offer_valid),
        .dma_list_ack_tag(dma_list_offer_tag),.dma_list_ack_epoch(execution_epoch),
        .dma_list_ack_generation(dma_list_offer_generation),.dma_list_ack_index(dma_list_offer_index),
        .dma_list_ack_accept(dma_list_ack_accept),.dma_list_offer_valid(dma_list_offer_valid),
        .dma_list_offer_tag(dma_list_offer_tag),.dma_list_offer_bad(dma_list_offer_bad),
        .dma_list_offer_generation(dma_list_offer_generation),.dma_list_offer_index(dma_list_offer_index),
        .dma_list_offer_address(dma_list_offer_address),
        .dma_copy(dma_copy),.dma_copy_snapshot(dma_copy_snapshot),
        .dma_offer_copy(dma_offer_copy),.dma_offer_source(dma_offer_source),
        .dma_cache_fetch_valid(dma_cache_fetch_valid),.dma_cache_fetch_tag(dma_cache_fetch_tag),
        .dma_cache_fetch_generation(dma_cache_fetch_generation),.dma_cache_fetch_source(dma_cache_fetch_source),
        .dma_cache_fetch_extent(dma_cache_fetch_extent),
        .dma_ifetch(dma_ifetch),.ifetch_write(ifetch_write),.ifetch_publish(ifetch_publish),.ifetch_tag(ifetch_tag),
        .ifetch_source(ifetch_source),.ifetch_base(ifetch_base),.ifetch_size(ifetch_size),.ifetch_address(ifetch_address),
        .ifetch_bytes(ifetch_bytes),.ifetch_data(ifetch_data),
        .trap_branch_write(trap_register_write && TRAP_BRANCH!=0),.trap_branch_register(3'(TRAP_REGISTER)),
        .debug_branch_register(debug_branch_register),.debug_branch_value(debug_branch_value),
        .trap_counter_write(trap_counter_repair || (trap_register_write && TRAP_COUNTER!=0)),.debug_counter(debug_counter),.debug_epilogue(debug_epilogue),.debug_rotation(debug_rotation),
        .debug_loop_index(debug_loop_index),.debug_loop_valid(debug_loop_valid),.debug_loop_pc(debug_loop_pc),.debug_loop_data(debug_loop_data),
        .loop_started(loop_started),.loop_interval_valid(loop_interval_valid),.loop_begin(loop_begin),.loop_end(loop_end),.loop_buffer_hits(loop_buffer_hits),
        .debug_preparation_register(debug_branch_register),.debug_preparation_word(debug_preparation_word),
        .debug_preparation_valid(debug_preparation_valid),.debug_preparation_pc(debug_preparation_pc),
        .debug_preparation_remaining(debug_preparation_remaining),.debug_preparation_length(debug_preparation_length),.debug_preparation_data(debug_preparation_data),
        .primary_fetches(primary_fetches),.preparation_fetches(preparation_fetches),
        .trap_ready(trap_ready),.fault_pc(fault_pc),.fault_cycle(fault_cycle),.fault_cause(fault_cause),
        .fault_address_valid(fault_address_valid),.fault_address(fault_address),.fault_ready_cycle(fault_ready_cycle),
        .clk(clk),.reset(reset),.start(start),.program_words(program_words),
        .handler_entry(handler_entry),.handler_user_words(handler_user_words),
        .handler_stack_floor(handler_stack_floor),.handler_stack_top(handler_stack_top),
        .debug_suspended(debug_suspended),.debug_predicates(debug_predicates),.handler_active(handler_active),
        .saved_fault_pc(saved_fault_pc),.saved_fault_cause(saved_fault_cause),
        .saved_fault_address_valid(saved_fault_address_valid),.saved_fault_address(saved_fault_address),
        .saved_fault_cycle(saved_fault_cycle),.saved_ready_cycle(saved_ready_cycle),
        .code_write(code_write),.code_address(code_address),.code_data(code_data),
        .local_write(local_write),.local_address(local_address),.local_data(local_data),
        .cache_region_base(cache_region_base),.cache_region_bytes(cache_region_bytes),
        .running(running),.halted(halted),.fault(fault),.pc(pc),.cycle(cycle),.issue_valid(issue_valid),.pipeline_busy(pipeline_busy),
        .debug_register(debug_register),.debug_value(debug_value),
        .debug_scalar_poison(debug_scalar_poison),.debug_vector_poison(debug_vector_poison),
        .debug_vector_register(debug_vector_register),.debug_vector_value(debug_vector_value),.debug_local_address(debug_local_address),.debug_local_value(debug_local_value),.debug_local_ready(debug_local_ready)
    );
    task automatic poison_write(input [63:0] edge_cycle,input vector_bank,input [5:0] destination);
        if(V1_POISON)$display("POISON_WB %0d %0d %0d",edge_cycle,vector_bank,destination);
    endtask

    generate if(V1_ENCODING)begin:trace_v1_boundaries
        integer lane,predicate;
        always @(posedge clk)if(!reset && running)begin
            for(lane=0;lane<2;lane=lane+1)begin
                if(dut.engine.middle_valid[lane])begin
                    $display("WB %0d 0 %0d %0d",cycle+1,dut.engine.middle_rd[lane],dut.engine.middle_data[lane]);
                    if(dut.engine.middle_poison[lane])poison_write(cycle+1,1'b0,dut.engine.middle_rd[lane]);
                end
                if(dut.engine.load_valid[lane][0] && dut.engine.load_rd[lane][0]!=0)begin
                    $display("WB %0d 0 %0d %0d",cycle+1,dut.engine.load_rd[lane][0],dut.engine.load_data[lane]);
                    if(dut.engine.load_poison_writeback[lane])poison_write(cycle+1,1'b0,dut.engine.load_rd[lane][0]);
                end
                if(dut.engine.low_valid[lane][0] && dut.engine.low_rd[lane][0]!=0)begin
                    $display("WB %0d 0 %0d %0d",cycle+1,dut.engine.low_rd[lane][0],dut.engine.low_data[lane][0]);
                    if(dut.engine.low_poison[lane][0])poison_write(cycle+1,1'b0,dut.engine.low_rd[lane][0]);
                end
                if(dut.engine.high_valid[lane][0] && dut.engine.high_rd[lane][0]!=0)begin
                    $display("WB %0d 0 %0d %0d",cycle+1,dut.engine.high_rd[lane][0],dut.engine.high_data[lane][0]);
                    if(dut.engine.high_poison[lane][0])poison_write(cycle+1,1'b0,dut.engine.high_rd[lane][0]);
                end
                if(dut.engine.issue_fire)begin
                    if(dut.engine.write_en[lane] && dut.engine.latency[lane]==1)begin
                        $display("WB %0d 0 %0d %0d",cycle+1,dut.engine.destinations[lane],dut.engine.values[lane]);
                        if(dut.engine.lane_poison[lane])poison_write(cycle+1,1'b0,dut.engine.destinations[lane]);
                    end
                    if(dut.engine.bwrite_en[lane])
                        $display("WB %0d 2 %0d %0d",cycle+1,dut.engine.destinations[lane][2:0],dut.engine.values[lane]);
                    if(dut.engine.memory_active[lane] && dut.engine.memory_store[lane] &&
                       !dut.engine.vector_memory[lane] && !dut.engine.buffered_store[lane])
                        $display("STORE %0d %0d %0d %0d",cycle+1,dut.engine.memory_address[lane],
                                 dut.engine.memory_width[lane],dut.engine.memory_store_data[lane]);
                end
            end
            if(dut.engine.issue_fire)begin
                for(predicate=1;predicate<16;predicate=predicate+1)
                    if(dut.engine.predicate_write_mask[predicate])
                        $display("WB %0d 1 %0d %0d",cycle+1,predicate,dut.engine.next_predicates[predicate]);
                if(dut.engine.counter_write)
                    $display("WB %0d 3 0 %0d",cycle+1,dut.engine.counter_value);
                if(dut.engine.epilogue_write)
                    $display("WB %0d 5 0 %0d",cycle+1,dut.engine.epilogue_value);
                if(dut.engine.rotation_write)
                    $display("WB %0d 6 0 %0d",cycle+1,dut.engine.rotation_value);
                if(dut.engine.preparation_request)
                    $display("WB %0d 2 %0d %0d",cycle+1,dut.engine.preparation_register,dut.engine.preparation_address);
                if(dut.engine.call_write)
                    $display("WB %0d 2 0 %0d",cycle+1,pc+{28'b0,dut.length});
            end
        end
    end endgenerate
    generate if(V1_SSB)begin:trace_store_epoch
        localparam integer WORD_BITS=$clog2(LOCAL_BYTES/8);
        integer saved;
        always @(posedge clk)if(!reset && running)begin
            if(dut.engine.ssb_busy && debug_local_ready)$fatal(1,"partial commit was visible to debug");
            if(dut.engine.ssb_publishing)
                for(saved=0;saved<16;saved=saved+1)
                    if(saved<dut.engine.ssb_count)
                        $display("STORE %0d %0d 8 %0d",cycle+1,
                            {dut.engine.ssb_addresses[saved*WORD_BITS +:WORD_BITS],3'b0},
                            dut.engine.ssb_data[saved*64 +:64]);
        end
    end endgenerate
    generate if(V1_VECTOR)begin:trace_vector_boundaries
        integer slot,port;
        always @(posedge clk) if(!reset && running)begin
            for(slot=0;slot<2;slot=slot+1)begin
                if(V1_BASE && dut.engine.vector_extension.gather_valid[slot][0])
                    $display("VWB %0d %0d %064h",cycle+1,
                        dut.engine.vector_extension.gather_rd[slot][0],
                        dut.engine.vector_extension.gather_payload[slot][0]);
                if(dut.engine.vector_extension.valid[slot][0])
                    $display("VWB %0d %0d %064h",cycle+1,
                        dut.engine.vector_extension.destination[slot][0],
                        dut.engine.vector_extension.load_value[slot]);
                if(dut.engine.issue_fire)begin
                    if(dut.engine.memory_post_write[slot])
                        $display("WB %0d 0 %0d %0d",cycle+1,dut.engine.memory_post_rd[slot],dut.engine.memory_post_value[slot]);
                    if(dut.engine.vector_memory[slot] && dut.engine.memory_active[slot] && dut.engine.memory_store[slot])
                        $display("VSTORE %0d %0d %064h",cycle+1,dut.engine.memory_address[slot],
                            dut.engine.vector_extension.vector_store_data[slot]);
                end
            end
            for(slot=0;slot<2;slot=slot+1)
                for(port=0;port<5;port=port+1)
                    if(dut.engine.f_write_valid[slot][port])begin
                        if(dut.engine.f_write_poison[slot][port])
                            poison_write(cycle+1,dut.engine.f_write_vector[slot][port],
                                         dut.engine.f_write_register[slot][port*6 +:6]);
                        if(dut.engine.f_write_vector[slot][port])
                            $display("VWB %0d %0d %064h",cycle+1,
                                dut.engine.f_write_register[slot][port*6 +:6],
                                dut.engine.f_write_data[slot][port*256 +:256]);
                        else
                            $display("WB %0d 0 %0d %0d",cycle+1,
                                dut.engine.f_write_register[slot][port*6 +:6],
                                dut.engine.f_write_data[slot][port*256 +:64]);
                    end
        end
    end endgenerate
    generate if(V1_CRYPTO)begin:trace_crypto_boundaries
        always @(posedge clk) if(!reset && running)begin
            if(dut.engine.x_wb2)begin
                $display("WB %0d 0 %0d %0d",cycle+1,dut.engine.x_wb2_rd,dut.engine.x_wb2_value);
                if(dut.engine.x_poison2)poison_write(cycle+1,1'b0,dut.engine.x_wb2_rd);
            end
            if(dut.engine.x_wb3)begin
                $display("WB %0d 0 %0d %0d",cycle+1,dut.engine.x_wb3_rd,dut.engine.x_wb3_value);
                if(dut.engine.x_poison3)poison_write(cycle+1,1'b0,dut.engine.x_wb3_rd);
            end
            if(dut.engine.vector_extension.sha_writeback)begin
                $display("VWB %0d %0d %064h",cycle+1,dut.engine.vector_extension.sha_wb_rd,
                    dut.engine.vector_extension.sha_poison ? 256'b0 : dut.engine.vector_extension.sha_result);
                if(dut.engine.vector_extension.sha_poison)
                    poison_write(cycle+1,1'b1,{1'b0,dut.engine.vector_extension.sha_wb_rd});
            end
            if(dut.engine.vector_extension.aes_writeback)begin
                $display("VWB %0d %0d %064h",cycle+1,dut.engine.vector_extension.aes_wb_rd,
                    dut.engine.vector_extension.aes_poison ? 256'b0 : dut.engine.vector_extension.aes_result);
                if(dut.engine.vector_extension.aes_poison)
                    poison_write(cycle+1,1'b1,{1'b0,dut.engine.vector_extension.aes_wb_rd});
            end
        end
    end endgenerate
    reg snapshot_cache=0,snapshot_cache_ready=0;
    generate if(V1_CACHE)begin:trace_cache
        integer entry,set_number,way,ways,order;
        reg [10:0] snapshot_entry;
        reg [9:0] replacement;
        always @(posedge clk)if(!reset && running)begin
            for(integer lane=0;lane<2;lane=lane+1)begin
                if(dut.engine.cache_scalar_write[lane])
                    $display("WB %0d 0 %0d %0d",cycle,dut.engine.cache_retire_scalar[lane*6 +:6],
                        dut.engine.cache_retire_values[lane*64 +:64]);
                if(dut.engine.cache_predicate_write[lane])
                    $display("WB %0d 1 %0d %0d",cycle,dut.engine.cache_retire_predicate[lane*4 +:4],
                        dut.engine.cache_retire_miss[lane]);
                if(dut.engine.cache_retire_store[lane])
                    $display("CACHE_STORE %0d %0d %0d %016h",cycle,dut.engine.cache_retire_addresses[lane*64 +:64],
                        dut.engine.cache_retire_store_bytes[lane*4 +:4],dut.engine.cache_retire_values[lane*64 +:64]);
            end
            if(|dut.engine.cache_transfer_issue)
                $display("CACHE_REQUEST %0d %0d %0d %0d %0d %0d %0d %0d %0d",cycle,pc,
                    dut.engine.cache_command_tag,dma_generation,dma_request_sequence,dut.engine.cache_command_kind,
                    dut.engine.cache_command_source,dut.engine.cache_command_lease_base,dut.engine.cache_command_lease_bytes);
            if(dma_cache_fetch_valid)
                $display("CACHE_FETCH %0d %0d %0d %0d %0d",cycle,dma_cache_fetch_tag,dma_cache_fetch_generation,
                    dma_cache_fetch_source,dma_cache_fetch_extent);
        end
        always @(posedge snapshot_cache)begin
            ways=int'(dut.engine.software_cache.cache_ways);
            if(ways==0)$display("CACHE_CONFIG 0 0 0");
            else begin
                $display("CACHE_CONFIG %0d %0d %0d",dut.engine.cache_active_base,
                    1<<dut.engine.software_cache.cache_line_shift,ways);
                for(entry=0;entry<int'(dut.engine.software_cache.cache_entries);entry=entry+1)begin
                    // Only the stopped testbench borrows the read-only scan
                    // port to dump the entire installed cache directory.
                    snapshot_entry=11'(entry);
                    force dut.engine.cache_scan_entry=snapshot_entry;
                    #1;
                    if(dut.engine.software_cache.scan_flags[0])begin
                        set_number=entry/ways;
                        way=entry%ways;
                        replacement=dut.engine.software_cache.cache.replacement.written[set_number] ?
                            dut.engine.software_cache.cache.replacement.order_by_set[set_number] : 10'h0e4;
                        order=dut.engine.software_cache.cache_lru ? int'(replacement[way*2 +:2]) :
                            (way+ways-int'(replacement[9:8]))%ways;
                        $display("CACHE_LINE %0d %0d %0d %0d %0d %0d",set_number,way,dut.engine.cache_scan_backing,
                            dut.engine.software_cache.scan_flags[2],dut.engine.software_cache.scan_flags[1],order);
                    end
                end
                release dut.engine.cache_scan_entry;
            end
            snapshot_cache_ready=1;
        end
    end endgenerate
    generate if(V1_HANDLER)begin:trace_handler_dispatch
        always @(posedge clk)
            if(!reset && dut.dispatch_handler)
                $display("DISPATCH %0d %0d %0d %0d %0d %0d %0d",
                    dut.dispatch_pc,fault_pc,fault_cycle,cycle,fault_cause,fault_address_valid,fault_address);
    end endgenerate
    reg snapshot_act=0;
    generate if(V1_ACT)begin:trace_alias_capture
        always @(posedge snapshot_act)begin
            for(integer a=0;a<32;a=a+1)
                if(dut.engine.alias_capture.table_state.occupied[a])
                    $display("ACT %0d %0d %0d %0d",
                        dut.engine.alias_capture.table_state.owners[a],
                        dut.engine.alias_capture.table_state.identity[a],
                        {dut.engine.alias_capture.table_state.addresses[a],3'b0},
                        dut.engine.alias_capture.table_state.valid[a]);
        end
    end endgenerate
    `include "tb_async_fabric.svh"
    `include "tb_dma_copy_fabric.svh"
    reg snapshot_async=0;
    reg snapshot_dma=0;
    generate if(V1_ASYNC)begin:trace_async
        always @(posedge clk)if(!reset && running)begin
            for(integer lane=0;lane<2;lane=lane+1)
                if(global_request_valid[lane])
                    $display("FABRIC_REQUEST %0d %0d %0d %0d %0d %0d %0d %0d %0d",cycle,pc,
                        global_request_tags[lane*4 +:4],global_request_generations[lane*128 +:128],
                        global_request_sequences[lane*128 +:128],global_request_addresses[lane*64 +:64],
                        global_request_opcodes[lane*6 +:6],global_request_operands[lane*64 +:64],
                        global_request_expected[lane*64 +:64]);
            if(wait_publish)begin
                $display("WAIT_PUBLISH %0d %0d",cycle,wait_sequence);
                if(wait_result_register!=0)
                    $display("WB %0d 0 %0d %0d",cycle,wait_result_register,wait_result_value);
            end
        end
        always @(posedge snapshot_async)
            for(integer tag=0;tag<16;tag=tag+1)
                if(dut.engine.async_memory.requests.state[tag]!=0)
                    $display("FABRIC_TAG %0d %0d %0d %0d %0d %0d",tag,
                        dut.engine.async_memory.requests.generation[tag],
                        dut.engine.async_memory.requests.order[tag],
                        dut.engine.async_memory.requests.state[tag],
                        dut.engine.async_memory.requests.data[tag],global_irreversible[tag]);
    end endgenerate
    generate if(V1_DMA_PUT)begin:trace_dma_leases
        for(genvar tag=0;tag<2;tag=tag+1)begin:slots
            always @(posedge snapshot_dma)begin
                if(dut.engine.dma_lease_valid[tag])
                    $display("DMA_LEASE %0d %0d %0d %0d %0d %0d",tag,
                        dut.engine.dma_inbound.slots.transfer.slot_active_generation[tag],
                        dut.engine.dma_inbound.slots.transfer.order[tag],dut.engine.dma_lease_bases[tag*64 +:64],
                        dut.engine.dma_lease_sizes[tag*64 +:64],dut.engine.dma_lease_writes[tag]);
                if(dut.engine.dma_list_leases[tag])
                    $display("DMA_LEASE %0d %0d %0d %0d %0d 0",tag,
                        dut.engine.dma_inbound.slots.transfer.slot_active_generation[tag],
                        dut.engine.dma_inbound.slots.transfer.order[tag],dut.engine.dma_list_bases[tag*64 +:64],
                        dut.engine.dma_list_sizes[tag*64 +:64]);
                if(dut.engine.dma_inbound.slots.transfer.stage_leases[tag])
                    $display("DMA_STAGE_LEASE %0d %0d %0d %0d %0d",tag,
                        dut.engine.dma_inbound.slots.transfer.slot_active_generation[tag],
                        dut.engine.dma_inbound.slots.transfer.order[tag],
                        dut.engine.dma_inbound.slots.transfer.payload_base[tag],
                        dut.engine.dma_inbound.slots.transfer.payload_size[tag]);
            end
        end
    end endgenerate
    generate if(V1_DMA)begin:trace_dma
        reg [255:0] committed_data;
        always @(posedge clk)if(!reset && running)begin
            if(dut.engine.dma_allocate && !dut.engine.cache_command)
                $display("DMA_REQUEST %0d %0d %0d %0d %0d %0d %0d %0d %0d",cycle,pc,
                    dma_request_tag,dma_generation,dma_request_sequence,dma_source,dma_destination,dma_bytes,dma_request);
            if(dma_request)
                $display("DMA_GEOMETRY %0d %0d %0d %0d",cycle,dma_rows,dma_row_bytes,$signed(dma_stride));
            if(dma_request && dma_put)$display("DMA_PUT %0d %0d",cycle,dma_request_tag);
            if(dma_request && dma_list)$display("DMA_LIST %0d %0d",cycle,dma_request_tag);
            if(dma_list_ack_accept)
                $display("DMA_DESCRIPTOR %0d %0d %0d %0d %0d %0d",cycle,dma_list_offer_tag,
                    dma_list_offer_generation,dma_list_offer_index,dma_list_offer_address,dma_list_offer_bad);
            if(dma_commit_bytes!=0)begin
                if(!dma_offer_valid || dma_commit_bytes!=dma_offer_bytes)$fatal(1,"commit without offered beat");
                if(V1_DMA_COPY)dma_peer_write(committed_data);
                else committed_data=dma_offer_data;
                $display("DMA_WRITE %0d %0d %0d %0d %0d %0d %064h",cycle,dma_offer_tag,
                    dma_offer_generation,dma_offer_offset,dma_offer_address,dma_commit_bytes,committed_data);
            end
            if(V1_DMA_COPY && dma_request && dma_copy)begin
                dma_peer_launch();
                $display("DMA_COPY %0d %0d %0d",cycle,dma_request_tag,dma_copy_snapshot);
            end
            if(dut.engine.dma_service_valid && !dut.engine.dma_service_stage)
                $display("DMA_SLICE %0d %0d %0d %064h %0d",cycle,
                    dut.engine.dma_service_address,dut.engine.dma_service_bytes,
                    dut.engine.dma_service_data,wait_publish);
            if(dma_request && dma_ifetch)
                $display("DMA_IFETCH %0d %0d %0d",cycle,dma_request_tag,dma_generation);
            if(ifetch_write)
                $display("IFETCH_BEAT %0d %0d %0d %064h",cycle,ifetch_address,ifetch_bytes,ifetch_data);
            if(ifetch_publish)
                $display("IFETCH_PUBLISH %0d %0d %0d %0d %0d %0d",cycle,ifetch_tag,
                    dma_active_generation,ifetch_source,ifetch_base,ifetch_size);
            if(wait_publish)$display("WAIT_PUBLISH %0d %0d",cycle,wait_sequence);
        end
    end endgenerate
    generate if(V1_IFETCH)begin:check_inactive_writes
        for(genvar bank=0;bank<16;bank=bank+1)begin:check_bank
            integer lane;
            reg [63:0] word_pc;
            reg [31:0] expected;
            always @(posedge clk)if(!reset && running && ifetch_write)begin
                for(lane=0;lane<int'(ifetch_bytes)/4;lane=lane+1)begin
                    word_pc=(ifetch_address/4)+64'(lane);
                    if(word_pc<64'(program_words) || word_pc>=64'(CODE_WORDS))
                        $fatal(1,"instruction staging outside the inactive suffix");
                    if(word_pc%16==64'(bank))begin
                        expected=ifetch_data[lane*32 +:32];
                        #1;
                        if(dut.banks[bank].words[word_pc/16]!==expected)
                            $fatal(1,"incorrect staged instruction SRAM word at %0d",word_pc);
                    end
                end
            end
        end
        always @(posedge clk)if(!reset && running && dut.code_limit!=program_words)
            $fatal(1,"staging changed executable extent");
    end endgenerate
    task read_dma_event;
        integer decoded;
        begin
            decoded=$fscanf(dma_file,"%h %h %h %h %h %h %h %h %h %h %h\n",
                dma_event_cycle,dma_event_epoch,dma_event_tag,dma_event_generation,dma_ingress_event,
                dma_event_offset,dma_event_data,dma_reply_event,dma_error,dma_expect_ingress,dma_expect_reply);
            if(decoded!=11 && !$feof(dma_file))$fatal(1,"invalid DMA event file");
            dma_event=decoded==11;
        end
    endtask
    task read_response;
        integer decoded;
        begin
            decoded=$fscanf(event_file,"%h %h %h %h %h %h %h\n",response_cycle,global_response_epoch,
                global_response_tag,global_response_generation,global_response_error,global_response_value,event_accept);
            if(decoded!=7 && !$feof(event_file))$fatal(1,"invalid global response record");
            event_ready=decoded==7;
        end
    endtask
    task tick;begin #5;clk=1;#5;clk=0;end endtask
    `include "tb_sc_fetched.svh"
    reg [LOCAL_BYTES/8-1:0] captured_local_words;
    generate if(V1_ERET)begin:track_resume_words
        // The verifier can retain aligned eight-byte stores as local word facts.
        // Remember their addresses and read the current physical bytes on capture,
        // including any subsequent narrower or vector writes.
        always @(posedge clk)
            if(reset || (start && !running))captured_local_words<=0;
            else if(dut.engine.issue_fire)
                for(integer lane=0;lane<2;lane=lane+1)
                    if(dut.engine.memory_active[lane] && dut.engine.memory_store[lane] &&
                       !dut.engine.vector_memory[lane] && dut.engine.memory_width[lane]==8)
                        captured_local_words[LA'(dut.engine.memory_address[lane]>>3)]<=1'b1;
    end endgenerate
    task automatic capture_resume(input anchor);
        integer bank,index;
        begin
            $display("RTL_RESUME %0d %0h %0h %0h %0h %0h %0h %0h %0h %0h %0h %0h %0h",
                anchor,execution_epoch,cycle,pc,saved_fault_pc,saved_fault_cycle,
                saved_ready_cycle,saved_fault_cause,resume_epc,resume_tvec,resume_tstatus,
                resume_selector,!pipeline_busy && dut.engine.ssb_count==0 &&
                dut.engine.act_valid==0 && dut.preparation_valid==0);
            // Captures are clock-free, with the physical debug mapping selected.
            for(bank=0;bank<2;bank=bank+1)begin
                debug_suspended=1'(bank);#1;
                $display("BANK %0h %0h %0h %0h",debug_predicates,debug_counter,debug_epilogue,debug_rotation);
                for(index=0;index<64;index=index+1)begin
                    debug_register=6'(index);#1;
                    $display("SCALAR %0h %0h",
                        !anchor && bank==0 && index==4 && $test$plusargs("mutate_resume_capture")
                            ? debug_value^64'd1 : debug_value,debug_scalar_poison);
                end
                for(index=0;index<32;index=index+1)begin
                    debug_vector_register=5'(index);#1;
                    $display("VECTOR %016h %016h %016h %016h %0h",
                        debug_vector_value[63:0],debug_vector_value[127:64],
                        debug_vector_value[191:128],debug_vector_value[255:192],debug_vector_poison);
                end
                for(index=0;index<8;index=index+1)begin
                    debug_branch_register=3'(index);#1;
                    $display("BRANCH %0h",debug_branch_value);
                end
            end
            debug_suspended=0;
            $display("LOCAL_WORDS %0h",$countones(captured_local_words));
            for(index=0;index<LOCAL_BYTES/8;index=index+1)
                if(captured_local_words[index])begin
                    debug_local_address=LA'(index);#1;
                    $display("LOCAL_WORD %0h %0h",index*8,debug_local_value);
                end
            $fflush();
        end
    endtask
    task automatic checked_return;
        reg [63:0] held_cycle,held_fetches,authorized_cycle;
        reg [31:0] held_pc;
        reg [127:0] authorized_epoch;
        integer fields;
        begin
            held_cycle=cycle;held_pc=pc;held_fetches=primary_fetches;
            if(resume_request && dut.engine.issue_fire)$fatal(1,"return issued before approval");
            capture_resume(0);
            fields=$fscanf(HOST_INPUT,"%h %h",authorized_epoch,authorized_cycle);
            if(fields!=2 || authorized_epoch==0)begin
                tick;tick;
                if(!resume_request || cycle!=held_cycle || pc!=held_pc || !handler_active ||
                   primary_fetches!=held_fetches)
                    $fatal(1,"denied return mutated the boundary");
                $display("RESUME_DENIED %0d %0d",cycle,pc);
                $finish;
            end
            if($test$plusargs("stale_resume"))begin
                resume_grant=1;resume_grant_epoch=authorized_epoch^128'd1;
                resume_grant_cycle=authorized_cycle;tick;
                if(!resume_request || cycle!=held_cycle || pc!=held_pc || primary_fetches!=held_fetches)
                    $fatal(1,"stale epoch advanced return");
                resume_grant_epoch=authorized_epoch;resume_grant_cycle=authorized_cycle-1;tick;
                if(!resume_request || cycle!=held_cycle || pc!=held_pc || primary_fetches!=held_fetches)
                    $fatal(1,"stale cycle advanced return");
                $display("STALE_RESUME_HELD %0d %0d",cycle,pc);
            end
            resume_grant_epoch=authorized_epoch;resume_grant_cycle=authorized_cycle;resume_grant=1;
            #1;if(!dut.engine.issue_fire)$fatal(1,"checked return did not issue");
        end
    endtask
    `include "tb_ifetch_append_driver.svh"
    initial begin
        expect_fault=$test$plusargs("fault");repair=$test$plusargs("repair");repair_mode=repair;
        if(V1_CACHE && $value$plusargs("cache_fixture=%d",cache_fixture))
            expect_fault=cache_fixture==1 ? 0 : 1;
        inject_write=$test$plusargs("write_while_running");
        inject_start=$test$plusargs("start_while_running");restart_once=$test$plusargs("restart_once");
        append_once=V1_IFETCH_ACTIVATE && $test$plusargs("append_image");
        tick;reset=0;
        if(cache_fixture!=0)sc_load_fixture();
        else if(V1_ERET)begin
            rc=$fscanf(HOST_INPUT,"%h %h %h %h %h %h",
                install_epoch,program_words,handler_entry,handler_user_words,handler_stack_floor,handler_stack_top);
            if(rc!=6 || install_epoch==0 || program_words==0 || program_words>CODE_WORDS)
                $fatal(1,"invalid checked return image header");
            for(n=0;n<program_words;n=n+1)begin
                if($fscanf(HOST_INPUT,"%h",code_data)!=1)$fatal(1,"incomplete checked code");
                code_write=1;code_address=CA'(n);tick;
            end
            code_write=0;
            for(n=0;n<CODE_WORDS/32;n=n+1)begin
                if($fscanf(HOST_INPUT,"%h %h",target_data,restart_data)!=2)
                    $fatal(1,"incomplete checked permission maps");
                target_write=1;restart_write=1;target_address=CA'(n);restart_word_address=CA'(n);tick;
            end
            target_write=0;restart_write=0;
        end else begin
        fd=$fopen("build/core.hex","r");if(fd==0)$fatal(1,"missing image");
        n=0;
        while(!$feof(fd))begin
            rc=$fscanf(fd,"%h\n",word);
            if(rc==1)begin code_write=1;code_address=CA'(n);code_data=word;tick;n=n+1;end
        end
        $fclose(fd);code_write=0;program_words=32'(n);
        if(!V1_IFETCH && $test$plusargs("stale_bitmap"))begin
            for(i=0;i<CODE_WORDS/32;i=i+1)begin target_write=1;target_address=CA'(i);target_data=32'hffffffff;tick;end
            target_write=0;
        end
        // The staging guard accepts one complete bitmap per load.
        if(!V1_IFETCH || !$test$plusargs("native"))
            for(i=0;i<CODE_WORDS/32;i=i+1)begin target_write=1;target_address=CA'(i);target_data=0;tick;end
        target_write=0;
        if($test$plusargs("native"))begin
            fd=$fopen("build/core.targets.hex","r");if(fd==0)$fatal(1,"missing target bitmap");
            n=0;
            while(!$feof(fd))begin rc=$fscanf(fd,"%h\n",word);if(rc==1)begin target_write=1;target_address=CA'(n);target_data=word;tick;n=n+1;end end
            $fclose(fd);target_write=0;
            if(n!=CODE_WORDS/32)$fatal(1,"incomplete target bitmap");
        end
        end
        for(i=0;i<($test$plusargs("all_memory")?LOCAL_BYTES/8:128);i=i+1)begin local_write=1;local_address=LA'(i);local_data=0;tick;end
        if(cache_fixture!=0)sc_seed_fixture();
        else if($test$plusargs("seed_memory"))begin
            fd=$fopen("build/core.local.hex","r");if(fd==0)$fatal(1,"missing initial memory");
            while(!$feof(fd))begin
                rc=$fscanf(fd,"%h %h\n",local_address,local_data);
                if(rc==2)begin local_write=1;tick;end
                else if(!$feof(fd))$fatal(1,"invalid initial memory record");
            end
            $fclose(fd);
        end
        if(V1_REPAIR && !V1_ERET)begin
            fd=$fopen("build/core.restart.hex","r");if(fd==0)$fatal(1,"missing restart geometry");
            n=0;
            while(!$feof(fd))begin
                rc=$fscanf(fd,"%h\n",word);
                if(rc==1)begin restart_write=1;restart_word_address=CA'(n);restart_data=word;tick;n=n+1;end
            end
            $fclose(fd);restart_write=0;
            if(n!=CODE_WORDS/32)$fatal(1,"incomplete restart geometry");
        end
        if(V1_HANDLER && !V1_ERET)begin
            fd=$fopen("build/core.handler.hex","r");if(fd==0)$fatal(1,"missing handler geometry");
            rc=$fscanf(fd,"%h %h %h %h\n",handler_entry,handler_user_words,handler_stack_floor,handler_stack_top);
            $fclose(fd);
            if(rc!=4)$fatal(1,"incomplete handler geometry");
        end
        if(V1_CACHE && cache_fixture==0)begin
            fd=$fopen("build/core.cache.hex","r");
            if(fd==0)$fatal(1,"missing verified cache range");
            rc=$fscanf(fd,"%h %h",cache_region_base,cache_region_bytes);
            $fclose(fd);
            if(rc!=2)$fatal(1,"invalid verified cache range");
        end
        if((V1_ASYNC || V1_DMA) && cache_fixture==0)begin
            install_epoch=128'd1;
            fd=$fopen("build/core.wait.hex","r");
            if(fd==0)$fatal(1,"missing verified wait configuration");
            rc=$fscanf(fd,"%h %h %h %h",timed_waits,async_wait_budget,dma_wait_budget,fence_wait_budget);
            $fclose(fd);
            if(rc!=4 || async_wait_budget==0 || dma_wait_budget==0 || fence_wait_budget==0)
                $fatal(1,"invalid verified wait configuration");
        end
        if(V1_ASYNC)begin
            load_fabric();
            if($test$plusargs("async_events"))begin
                event_file=$fopen("build/core.responses.hex","r");
                if(event_file==0)$fatal(1,"missing asynchronous response stream");
                read_response();
            end
        end
        if(V1_DMA)begin
            install_epoch=128'd1;
            if(V1_DMA_COPY && cache_fixture==0)load_fabric();
            if($test$plusargs("dma_events"))begin
                dma_file=$fopen("build/core.dma.hex","r");
                if(dma_file==0)$fatal(1,"missing DMA event file");
                read_dma_event();
            end
            probe_dma=$value$plusargs("dma_probe_word=%h",probe_word) &&
                $value$plusargs("dma_probe_value=%h",probe_expected);
        end
        local_write=0;start=1;tick;start=0;
        if(cache_fixture!=0)begin cache_region_base=0;cache_region_bytes=0;end
        if(V1_ERET)$display("RTL_BOOT %0h",execution_epoch);
        done=0;
        for(i=0;i<100000 && !done;i=i+1)begin
            #1;
            if(cache_fixture!=0)sc_drive_fixture();
            if(V1_ERET && handler_active && cycle==saved_ready_cycle+1)capture_resume(1);
            if(V1_ERET && resume_request)checked_return();
            if(V1_ASYNC && event_ready && response_cycle<=cycle)begin
                if(response_cycle!=cycle)$fatal(1,"missed global response cycle");
                prepare_fabric_response();
                global_response_valid=1;#1;
                if(global_response_accept!=1'(event_accept))$fatal(1,"unexpected response decision at %0d",cycle);
                $display("FABRIC_RESPONSE %0d %0d %0d %0d",cycle,global_response_tag,
                    global_response_generation,global_response_accept);
            end
            if(V1_DMA && dma_event && dma_event_cycle<=cycle)begin
                if(dma_event_cycle!=cycle)$fatal(1,"missed DMA event cycle");
                dma_ingress=dma_ingress_event==1;dma_progress=dma_ingress_event==2;
                dma_response=1'(dma_reply_event);#1;
                if(dma_ingress_accept!==(dma_ingress && 1'(dma_expect_ingress)) ||
                   dma_progress_accept!==(dma_progress && 1'(dma_expect_ingress)) ||
                   dma_response_accept!==1'(dma_expect_reply))
                    $fatal(1,"unexpected DMA event decision at %0d",cycle);
            end
            if(V1_DMA && probe_dma && dut.engine.dma_waiting && !wait_publish)begin
                debug_local_address=LA'(probe_word);#1;
                if(debug_local_value!==probe_expected)$fatal(1,"private DMA data became visible early");
            end
            if(issue_valid && (!V1_ENCODING || dut.engine.issue_fire || dut.wait_prefetch))
                $display("ISSUE %0d %0d",cycle,pc);
            if(V1_ASYNC && dut.engine.async_waiting && !wait_publish)begin
                debug_register=wait_result_register;#1;
                if(debug_value!=hidden_wait_original)$fatal(1,"early wait value escaped before publication");
            end
            if(V1_ASYNC && dut.wait_prefetch)
                hidden_wait_original=dut.engine.wait_fence ? 64'b0 :
                    dut.engine.issue_scalar[dut.engine.wait_destination];
            // Host attempts during execution must not modify either SRAM.
            if(inject_write)begin target_write=1;target_address=0;target_data=0;code_write=1;code_address=0;code_data=0;local_write=1;local_address=0;local_data=64'hffffffffffffffff;end
            if(inject_start && i==2)start=1;
            tick;start=0;resume_grant=0;
            if(cache_fixture!=0)sc_release_fixture();
            if(V1_DMA && (dma_ingress || dma_progress || dma_response))begin
                dma_ingress=0;dma_progress=0;dma_response=0;
                read_dma_event();
            end
            if(V1_ASYNC && global_response_valid)begin
                global_response_valid=0;
                read_response();
            end
            if(trap_ready && repair)begin
                $display("TRAP %0d %0d %0d",fault_pc,fault_cycle,cycle);
                $display("CAUSE %0d",fault_cause);
                begin:save_context
                    integer saved_index;
                    for(saved_index=0;saved_index<64;saved_index=saved_index+1)begin debug_register=6'(saved_index);#1;$display("SAVED_REG %0d %0d",saved_index,debug_value);end
                    for(saved_index=0;saved_index<8;saved_index=saved_index+1)begin debug_branch_register=3'(saved_index);#1;$display("SAVED_BREG %0d %0d",saved_index,debug_branch_value);end
                    for(saved_index=0;saved_index<128;saved_index=saved_index+1)begin debug_local_address=LA'(saved_index);#1;$display("SAVED_MEM %0d %0d",saved_index,debug_local_value);end
                end
                target_write=1;target_address=0;target_data=0;code_write=1;code_address=CA'(fault_pc);code_data=0;
                if($test$plusargs("repair_lc"))begin trap_counter_repair=1;tick;trap_counter_repair=0;end
                trap_register_write=1;trap_resume=1;tick;target_write=0;code_write=0;trap_register_write=0;trap_resume=0;repair=0;
            end
            if(fault && !expect_fault && !(V1_HANDLER && !handler_active && dut.engine.tvec!=0))
                $fatal(1,"unexpected fault at %0d, cause %0d",pc,fault_cause);
            if(halted && restart_once)begin
                // Allow running to deassert, then perform a real warm restart.
                // Host clocks while halted do not consume modeled core cycles.
                tick;start=1;tick;start=0;restart_once=0;
                if(loop_started || loop_interval_valid || debug_counter!=0)$fatal(1,"stale loop state after restart");
                begin:check_restart
                    integer entry;
                    for(entry=0;entry<8;entry=entry+1)begin
                        debug_branch_register=3'(entry);#1;
                        if(debug_preparation_valid || debug_branch_value!=0)$fatal(1,"stale prepared/branch state after restart");
                    end
                    for(entry=0;entry<128;entry=entry+1)begin
                        debug_loop_index=7'(entry);#1;if(debug_loop_valid)$fatal(1,"stale loop word after restart");
                    end
                end
                $display("RESTART_CLEAR");
            end
            if(halted && append_once)begin
                checked_append();
                append_once=0;
            end
            if(halted || trap_ready)done=1;
        end
        code_write=0;local_write=0;target_write=0;
        if(!done)$fatal(1,"timeout");
        if(cache_fixture!=0)sc_check_fixture();
        if(V1_IFETCH && halted && program_words<CODE_WORDS)begin:check_staged_start
            reg [63:0] stopped_cycle;
            reg [127:0] stopped_epoch;
            stopped_cycle=cycle;stopped_epoch=execution_epoch;
            tick;
            program_words=program_words+1;install_epoch=stopped_epoch+1;
            start=1;tick;start=0;
            program_words=program_words-1;
            if(running || !halted || cycle!=stopped_cycle || execution_epoch!=stopped_epoch ||
               dut.code_limit!=program_words)
                $fatal(1,"raw start exposed inactive instruction bytes");
            $display("IFETCH_RAW_START_HELD");
        end
        if(V1_DMA && trap_ready && (dma_offer_valid || dma_list_offer_valid || dma_cache_fetch_valid))
            $fatal(1,"DMA offer after the fault-ready boundary");
        if(V1_ASYNC && event_file!=0)begin
            // Probe an extra response after the last modeled boundary with
            // a pending tag, rather than withholding it in the test driver.
            while(event_ready && response_cycle==cycle && event_accept==0)begin
                global_response_valid=1;#1;
                if(global_response_accept)$fatal(1,"response accepted after execution stopped");
                $display("FABRIC_RESPONSE %0d %0d %0d 0",cycle,global_response_tag,global_response_generation);
                tick;global_response_valid=0;
                read_response();
            end
            if(event_ready)$fatal(1,"unconsumed response event");
            $fclose(event_file);
        end
        if(V1_DMA && dma_file!=0)begin
            if(dma_event)$fatal(1,"unconsumed DMA event");
            $fclose(dma_file);
        end
        if((V1_ASYNC || V1_DMA) && fault && fault_cause==5'd9)
            $display("ASYNC_FAULT %0d %0d",external_fault_tag,external_fault_generation);
        if(V1_DMA_PUT)begin
            $display("DMA_CONFIRMED %0d %0d",dma_confirmed[63:0],dma_confirmed[127:64]);
            if(V1_DMA_LIST)$display("DMA_BLOCKS %0d %0d",dma_confirmed_blocks[63:0],dma_confirmed_blocks[127:64]);
            snapshot_dma=1;#1;
        end
        if(V1_ASYNC)begin snapshot_async=1;#1;end
        if(V1_DMA_COPY)
            for(i=0;i<fabric_used;i=i+1)$display("DMA_FABRIC %0d %0d",fabric_address[i],fabric_value[i]);
        if(expect_fault && !fault && !repair_mode)$fatal(1,"expected fault");
        $display("FAULT %0d",fault);
        if(fault)begin
            $display("FAULT_CONTEXT %0d %0d %0d %0d",fault_pc,fault_cycle,fault_ready_cycle,fault_cause);
            if(V1_TRAP || V1_ASYNC || V1_DMA)$display("FAULT_ADDRESS %0d %0d",fault_address_valid,fault_address);
        end
        $display("CYCLES %0d",cycle);
        $display("PRED %0d",debug_predicates);
        for(i=0;i<64;i=i+1)begin
            debug_register=6'(i);#1;
            $display("REG %0d %0d",i,debug_value);
            if(V1_POISON && debug_scalar_poison)$display("POISON_REG 0 %0d",i);
        end
        for(i=0;i<8;i=i+1)begin debug_branch_register=3'(i);#1;$display("BREG %0d %0d",i,debug_branch_value);end
        for(i=0;i<($test$plusargs("all_memory")?LOCAL_BYTES/8:128);i=i+1)begin debug_local_address=LA'(i);#1;$display("MEM %0d %0d",i,debug_local_value);end
        if(V1_VECTOR)for(i=0;i<32;i=i+1)begin
            debug_vector_register=5'(i);#1;
            $display("VREG %0d %064h",i,debug_vector_value);
            if(V1_POISON && debug_vector_poison)$display("POISON_REG 1 %0d",i);
        end
        $display("FETCHES %0d %0d %0d",primary_fetches,preparation_fetches,loop_buffer_hits);
        for(i=0;i<8;i=i+1)begin
            debug_branch_register=3'(i);#1;
            $display("PREP %0d %0d %0d %0d %0d",i,debug_preparation_valid,debug_preparation_pc,debug_preparation_remaining,debug_preparation_length);
            for(control_word_index=0;control_word_index<12;control_word_index=control_word_index+1)begin
                debug_preparation_word=4'(control_word_index);#1;$display("PWORD %0d %0d %0d",i,control_word_index,debug_preparation_data);
            end
        end
        $display("LC %0d",debug_counter);
        $display("EC %0d",debug_epilogue);
        $display("RRB %0d",debug_rotation);
        if(V1_SSB)begin
            $display("SSB_COUNT %0d",dut.engine.ssb_count);
            for(i=0;i<16;i=i+1)
                if(i<dut.engine.ssb_count)
                    $display("SSB %0d %0d",
                        {dut.engine.ssb_addresses[i*LA +:LA],3'b0},dut.engine.ssb_data[i*64 +:64]);
        end
        $display("LOOP %0d %0d %0d %0d",loop_started,loop_interval_valid,loop_begin,loop_end);
        for(i=0;i<128;i=i+1)begin
            debug_loop_index=7'(i);#1;$display("LWORD %0d %0d %0d %0d",i,debug_loop_valid,debug_loop_pc,debug_loop_data);
        end
        snapshot_cache=1;snapshot_act=1;#1;
        if(V1_CACHE)wait(snapshot_cache_ready);
        if(V1_HANDLER && handler_active)begin
            debug_suspended=1;#1;
            $display("USER_FAULT %0d %0d %0d %0d %0d %0d",
                saved_fault_pc,saved_fault_cycle,saved_ready_cycle,saved_fault_cause,
                saved_fault_address_valid,saved_fault_address);
            $display("USER_CONTROL %0d %0d %0d %0d",
                debug_predicates,debug_counter,debug_epilogue,debug_rotation);
            for(i=0;i<64;i=i+1)begin
                debug_register=6'(i);#1;
                $display("USER_R %0d %0d %0d",i,debug_value,debug_scalar_poison);
            end
            for(i=0;i<32;i=i+1)begin
                debug_vector_register=5'(i);#1;
                $display("USER_V %0d %064h %0d",i,debug_vector_value,debug_vector_poison);
            end
            for(i=0;i<8;i=i+1)begin
                debug_branch_register=3'(i);#1;
                $display("USER_B %0d %0d",i,debug_branch_value);
            end
        end
        $finish;
    end
endmodule
