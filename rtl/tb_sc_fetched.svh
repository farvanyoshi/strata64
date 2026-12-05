// Test-only encoded programs for the pre-transaction fetched-cache gate.
// The host seeds local bytes while stopped. Force is confined to the
// testbench and models two already validated fill publications.
integer cache_fixture=0;
localparam [63:0] SC_FIRST=64'ha1b2_c3d4_5566_7788,SC_SECOND=64'hffee_ddcc_bbaa_9988;

function automatic [31:0] sc_word(
    input bit stop,input [2:0] cls,input [5:0] opcode,input [3:0] guard,input [5:0] rd,ra,rb
);
    sc_word={stop,cls,guard,opcode,rd,ra,rb};
endfunction

task automatic sc_emit(input [31:0] instruction);
    code_write=1;code_address=CA'(program_words);code_data=instruction;tick;
    program_words=program_words+1;
endtask

task automatic sc_movi(input bit stop,input [5:0] rd,input [33:0] value);
    sc_emit(sc_word(0,1,13,0,rd,0,value[5:0]));
    sc_emit({stop,3'd5,value[33:6]});
endtask

task automatic sc_load_fixture;
    sc_movi(0,1,256);sc_movi(1,2,34'hc16);
    sc_emit(sc_word(1,0,37,0,0,1,2));              // c2 configure two 64-byte sets
    sc_movi(0,3,4);sc_movi(1,4,64);               // c3 fill set 0
    sc_movi(0,5,34'h1234_5678);sc_movi(1,6,128);  // c4 fill set 1
    case(cache_fixture)
        1:begin
            sc_emit(sc_word(0,0,38,0,8,3,2));     // c5 zero-extended high word
            sc_emit(sc_word(1,0,39,0,9,4,3));
            sc_emit(sc_word(1,4,1,0,0,0,3));      // c6–8
            sc_emit(sc_word(0,0,40,0,5,3,4));     // c9 byte-masked store
            sc_emit(sc_word(0,0,41,0,8,4,5));     // c9 source bypass from c5
            sc_emit(sc_word(1,1,0,0,10,8,0));     // c9 integer result bypass
            sc_emit(sc_word(1,4,1,0,0,0,3));      // c10–12
            sc_emit(sc_word(0,0,39,0,11,0,6));    // c13 same-boundary store bypass
            sc_emit(sc_word(1,0,39,0,12,4,7));
            sc_emit(sc_word(1,4,1,0,0,0,3));      // c14–16
            sc_emit(sc_word(1,1,0,0,13,11,12));   // c17 use both results
            sc_emit(sc_word(1,0,39,0,9,6,8));     // c18 miss retains r9
            sc_emit(sc_word(1,4,1,0,0,0,3));      // c19–21
            sc_emit(sc_word(0,0,39,9,9,3,10));    // c22 false guard on bad address
            sc_emit(sc_word(0,1,0,8,14,8,0));     // c22 pMiss bypass
            sc_emit(sc_word(1,1,0,9,15,8,0));
            sc_emit(sc_word(1,0,43,0,0,0,0));     // c23 pin hit
            sc_emit(sc_word(1,0,44,0,0,0,0));     // c24 unpin
            sc_emit(sc_word(1,0,46,0,0,6,0));     // c25 invalidate miss
        end
        2:begin
            sc_emit(sc_word(1,0,39,0,8,0,2));     // c5 publishes during fault drain
            sc_emit(sc_word(0,0,39,0,9,4,3));     // c6 whole bundle cancelled
            sc_emit(sc_word(0,0,1,0,5,1,0));      // raw store into cache range
            sc_emit(sc_word(1,1,0,0,10,5,0));
        end
        3:sc_emit(sc_word(1,0,39,0,8,0,0));       // reserved pMiss p0
        4:begin end                               // configuration lacks ownership
        5:begin
            sc_emit(sc_word(1,0,40,0,5,3,4));     // c5 older store
            sc_emit(sc_word(1,4,1,0,0,0,3));
            sc_emit(sc_word(0,0,39,0,8,0,2));     // c9 canceled by same-set conflict
            sc_emit(sc_word(0,0,39,0,9,0,3));
            sc_emit(sc_word(1,1,0,0,10,5,0));
        end
        default:$fatal(1,"unknown cache fixture");
    endcase
    sc_emit(sc_word(1,4,2,0,0,0,0));
    code_write=0;
    for(integer entry=0;entry<CODE_WORDS/32;entry=entry+1)begin
        target_write=1;target_address=CA'(entry);target_data=0;tick;
    end
    target_write=0;
endtask

task automatic sc_seed_fixture;
    local_write=1;local_address=LA'(32);local_data=SC_FIRST;tick;
    local_address=LA'(40);local_data=SC_SECOND;tick;local_write=0;
    cache_region_base=cache_fixture==4 ? 64'd128 : 64'd256;
    cache_region_bytes=128;
endtask

task automatic sc_drive_fixture;
    if(cycle==2)
        $display("SC_CONFIG %0d %h %h %h %h cause=%0d",
            cycle,dut.engine.cache_config_base,dut.engine.cache_config_word,
            dut.installed_cache_base,dut.installed_cache_bytes,dut.engine.cache_config_cause);
    if(cache_fixture!=4 && cycle==3)begin
        force dut.engine.cache_fill_install=1'b1;
        force dut.engine.cache_fill_set=11'd0;
        force dut.engine.cache_fill_way=2'd0;
        force dut.engine.cache_fill_backing=64'd0;
    end else if(cache_fixture!=4 && cycle==4)begin
        force dut.engine.cache_fill_install=1'b1;
        force dut.engine.cache_fill_set=11'd1;
        force dut.engine.cache_fill_way=2'd0;
        force dut.engine.cache_fill_backing=64'd64;
    end
endtask

task automatic sc_release_fixture;
    release dut.engine.cache_fill_install;
    release dut.engine.cache_fill_set;
    release dut.engine.cache_fill_way;
    release dut.engine.cache_fill_backing;
endtask

task automatic sc_check_reg(input [5:0] regno,input [63:0] expected);
    debug_register=regno;#1;
    if(debug_value!==expected)
        $fatal(1,"fixture %0d r%0d got %h expected %h",cache_fixture,regno,debug_value,expected);
endtask

task automatic sc_check_memory(input [LA-1:0] word_addr,input [63:0] expected);
    debug_local_address=word_addr;#1;
    if(debug_local_value!==expected)
        $fatal(1,"fixture %0d LS word %0d got %h expected %h",
            cache_fixture,word_addr,debug_local_value,expected);
endtask

task automatic sc_check_fault(input [4:0] cause,input [63:0] detected,ready,
    input bit has_address,input [63:0] address
);
    if(!fault || !trap_ready || fault_cause!==cause || fault_cycle!==detected ||
            fault_ready_cycle!==ready || cycle!==ready || fault_address_valid!==has_address ||
            (has_address && fault_address!==address))
        $fatal(1,"fixture %0d trap cause %0d at %0d ready %0d addr %b/%h",
            cache_fixture,fault_cause,fault_cycle,fault_ready_cycle,fault_address_valid,fault_address);
endtask

task automatic sc_check_fixture;
    case(cache_fixture)
        1:begin
            if(!halted || fault || cycle!=27 || debug_predicates!==16'h0101)
                $fatal(1,"cache lookup issue/retirement cycle or pMiss values differ");
            sc_check_reg(8,64'ha1b2_c3d4);sc_check_reg(9,SC_SECOND);
            sc_check_reg(10,64'ha1b2_c3d4);sc_check_reg(11,64'h1234_5678_5566_7788);
            sc_check_reg(12,64'ha1b2_c3d4);sc_check_reg(13,64'h1234_5678_f719_3b5c);
            sc_check_reg(14,64'ha1b2_c3d4);sc_check_reg(15,0);
            sc_check_memory(LA'(32),64'h1234_5678_5566_7788);
            sc_check_memory(LA'(40),64'ha1b2_c3d4);
        end
        2:begin
            sc_check_fault(7,6,9,1,256);
            sc_check_reg(8,SC_FIRST);sc_check_reg(9,0);sc_check_reg(10,0);
            sc_check_memory(LA'(32),SC_FIRST);sc_check_memory(LA'(40),SC_SECOND);
        end
        3:begin
            sc_check_fault(6,5,5,1,13);
            sc_check_reg(8,0);
        end
        4:begin
            sc_check_fault(7,2,2,0,0);
            if(dut.engine.cache_active_bytes!=0)$fatal(1,"denied configuration changed active cache");
        end
        5:begin
            sc_check_fault(7,9,9,0,0);
            sc_check_reg(8,0);sc_check_reg(9,0);sc_check_reg(10,0);
            sc_check_memory(LA'(32),64'h1234_5678_5566_7788);
        end
        default:$fatal(1,"unknown cache fixture");
    endcase
    $display("PASS: fetched cache fixture %0d, resolved at cycle %0d",cache_fixture,cycle);
endtask
