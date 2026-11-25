// Small testbench transport. The DUT owns issue order and tag acceptance.
// This peer samples memory at the response boundary and commits only on ACK.
localparam integer FABRIC_WORDS=256;
localparam [5:0] FABRIC_LOAD=12,FABRIC_STORE=30,FABRIC_ADD=31,FABRIC_CAS=32,FABRIC_SWAP=33;
reg [63:0] fabric_address[0:FABRIC_WORDS-1],fabric_value[0:FABRIC_WORDS-1];
integer fabric_used=0;
reg [5:0] offered_opcode[0:15];
reg [63:0] offered_address[0:15],offered_data[0:15],offered_expected[0:15];
reg [63:0] fabric_write_address,fabric_write_value;

function automatic integer fabric_find(input [63:0] address);
    begin
        fabric_find=-1;
        for(integer word_index=0;word_index<fabric_used;word_index=word_index+1)
            if(fabric_address[word_index]==address)fabric_find=word_index;
    end
endfunction

task automatic fabric_store(input [63:0] address,input [63:0] value);
    integer slot;
    begin
        slot=fabric_find(address);
        if(slot==-1)begin
            if(fabric_used==FABRIC_WORDS)$fatal(1,"test fabric is out of words");
            slot=fabric_used;
            fabric_used=fabric_used+1;
            fabric_address[slot]=address;
        end
        fabric_value[slot]=value;
    end
endtask

task load_fabric;
    integer inbound,decoded;
    reg [63:0] address,value;
    begin
        inbound=$fopen("build/core.fabric.hex","r");
        if(inbound==0)$fatal(1,"missing test fabric initialization");
        while(!$feof(inbound))begin
            decoded=$fscanf(inbound,"%h %h\n",address,value);
            if(decoded==2)fabric_store(address,value);
            else if(!$feof(inbound))$fatal(1,"invalid test fabric word");
        end
        $fclose(inbound);
    end
endtask

task prepare_fabric_response;
    integer slot;
    reg [63:0] old,result;
    begin
        global_response_written=0;
        if(event_accept && !global_response_error)begin
            fabric_write_address=offered_address[global_response_tag];
            slot=fabric_find(fabric_write_address);
            old=slot<0 ? 64'b0 : fabric_value[slot];
            result=old;
            fabric_write_value=offered_data[global_response_tag];
            case(offered_opcode[global_response_tag])
                FABRIC_LOAD:begin end
                FABRIC_STORE:begin global_response_written=1;result=0;end
                FABRIC_ADD:begin
                    global_response_written=1;
                    fabric_write_value=old+offered_data[global_response_tag];
                end
                FABRIC_CAS:global_response_written=old==offered_expected[global_response_tag];
                FABRIC_SWAP:global_response_written=1;
                default:$fatal(1,"response has no issued global command");
            endcase
            if(result!==global_response_value)$fatal(1,"test response value differs from live fabric memory");
            global_response_value=result;
        end
    end
endtask

generate if(V1_ASYNC)begin:data_fabric
    always @(posedge clk)if(!reset && running)begin
        if(global_response_accept && global_response_written)begin
            fabric_store(fabric_write_address,fabric_write_value);
            $display("GLOBAL_STORE %0d %0d %0d",cycle,fabric_write_address,fabric_write_value);
        end
        for(integer lane=0;lane<2;lane=lane+1)begin
            if(global_request_valid[lane])begin
                offered_opcode[global_request_tags[lane*4 +:4]]=global_request_opcodes[lane*6 +:6];
                offered_address[global_request_tags[lane*4 +:4]]=global_request_addresses[lane*64 +:64];
                offered_data[global_request_tags[lane*4 +:4]]=global_request_operands[lane*64 +:64];
                offered_expected[global_request_tags[lane*4 +:4]]=global_request_expected[lane*64 +:64];
            end
        end
    end
end endgenerate
