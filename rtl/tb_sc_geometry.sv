module tb_sc_geometry #(
    parameter integer LOCAL_BYTES=524288,
    parameter [63:0] DRAM_BYTES=64'd1073741824,
    parameter [63:0] SHARED_BYTES=64'd33554432
);
    localparam [63:0] SHARED_BASE=64'h1000_0000_0000_0000;
    localparam [63:0] REMOTE_BASE=64'h2000_0000_0000_0000;
    localparam [63:0] CORE_STRIDE=64'h0001_0000_0000_0000;
    localparam [63:0] OWNER_STRIDE=64'h0000_4000_0000_0000;
    reg [63:0] config_base=0,config_word=0;
    wire config_illegal,config_enabled,config_lru;
    wire [3:0] config_line_shift,config_set_shift;
    wire [2:0] config_ways;
    wire [10:0] config_line_bytes;
    wire [11:0] config_sets,config_entries;
    wire [21:0] config_bytes;
    reg [63:0] active_base=0,address=0;
    reg [3:0] active_line_shift=0,active_set_shift=0;
    reg [2:0] active_ways=0;
    reg whole_line=0,dword=0;
    reg [1:0] way=0;
    wire [3:0] region;
    wire [63:0] line_address,global_start;
    wire [10:0] global_bytes,set_index,entry_index;
    wire [9:0] byte_offset;
    wire [63:0] local_set_base,local_way_base,local_address;
    wire [12:0] local_set_bytes;
    wire way_valid,bad_address;
    integer configs=0,addresses=0;

    strata_sc_geometry #(.LOCAL_BYTES(LOCAL_BYTES),.DRAM_BYTES(DRAM_BYTES),.SHARED_BYTES(SHARED_BYTES)) dut(.*);

    // Check bound by subtraction after confirming that the start is inside
    // the aperture. The oracle never uses the RTL's widened-add predicates.
    function automatic bit contains(input [63:0] start,bytes,base,capacity);
        return start>=base && start-base<capacity && bytes<=capacity-(start-base);
    endfunction

    task automatic check_config(input [63:0] base,word);
        integer log_line,log_sets,ways,sets,line,entries;
        reg [63:0] extent;
        bit enabled,lru,legal;
        log_line=int'(word%16);
        log_sets=int'((word/16)%16);
        ways=int'((word/256)%4)+1;
        line=2**log_line;
        sets=2**log_sets;
        entries=sets*ways;
        extent=64'(entries)*64'(line);
        enabled=((word/2048)%2)!=0;
        lru=((word/1024)%2)!=0;
        legal=enabled ?
            word<4096 && log_line>=6 && log_line<=10 && log_sets<=11 &&
            entries<=2048 && base%64'(line)==0 && contains(base,extent,0,64'(LOCAL_BYTES)) :
            word==0 && base==0;

        config_base=base;config_word=word;#1;
        if(config_illegal!==!legal || config_enabled!==(enabled && legal))
            $fatal(1,"wrong configuration status for base %h word %h",base,word);
        if(enabled && legal)begin
            if(config_lru!==lru || config_line_shift!==4'(log_line) || config_set_shift!==4'(log_sets) ||
                    config_ways!==3'(ways) || config_line_bytes!==11'(line) || config_sets!==12'(sets) ||
                    config_entries!==12'(entries) || config_bytes!==22'(extent))
                $fatal(1,"wrong enabled geometry for base %h word %h",base,word);
        end else if({config_lru,config_line_shift,config_set_shift,config_ways,
                config_line_bytes,config_sets,config_entries,config_bytes}!='0)
            $fatal(1,"invalid or disabled geometry supplied active facts");
        configs=configs+1;
    endtask

    task automatic check_address(
        input [63:0] pointer,input bit line_mode,double_mode,input [1:0] selected_way
    );
        reg [63:0] line,sets,ways,aligned,set_number,lane,slot,ls_set,ls_way,start,span,owner_base;
        bit in_aperture,valid,legal_way;
        line=64'd2**active_line_shift;
        sets=64'd2**active_set_shift;
        ways=64'(active_ways);
        aligned=(pointer/line)*line;
        lane=pointer%line;
        set_number=(pointer/line)%sets;
        slot=set_number*ways+64'(selected_way);
        ls_set=active_base+set_number*ways*line;
        ls_way=active_base+slot*line;
        start=line_mode ? aligned : pointer;
        span=line_mode ? line : double_mode ? 64'd8 : 64'd4;
        in_aperture=contains(start,span,0,DRAM_BYTES) || contains(start,span,SHARED_BASE,SHARED_BYTES);
        for(integer core=0;core<2;core=core+1)
            for(integer owner=0;owner<4;owner=owner+1)begin
                owner_base=REMOTE_BASE+64'(core)*CORE_STRIDE+64'(owner)*OWNER_STRIDE;
                in_aperture=in_aperture || contains(start,span,owner_base,64'(LOCAL_BYTES));
            end
        valid=in_aperture && (line_mode || (pointer%span==0 && span<=line-lane));
        legal_way=64'(selected_way)<ways;

        address=pointer;whole_line=line_mode;dword=double_mode;way=selected_way;#1;
        if(bad_address!==!valid || region!==4'(pointer/64'h1000_0000_0000_0000) ||
                global_start!==start || global_bytes!==11'(span))
            $fatal(1,"wrong global geometry for %h, line %0d, span %0d",pointer,line,span);
        if(line_address!==aligned || set_index!==11'(set_number) || byte_offset!==10'(lane) ||
                local_set_base!==ls_set || local_set_bytes!==13'(ways*line) || way_valid!==legal_way)
            $fatal(1,"wrong set geometry for %h, line %0d, sets %0d, way %0d",pointer,line,sets,selected_way);
        if(legal_way && (entry_index!==11'(slot) || local_way_base!==ls_way || local_address!==ls_way+lane))
            $fatal(1,"wrong local way geometry for %h, line %0d, ways %0d, way %0d",pointer,line,ways,selected_way);
        addresses=addresses+1;
    endtask

    reg [63:0] inputs[0:32],end_base;
    integer encoded_config,line_size,cache_size;
    initial begin
        for(integer word=0;word<4096;word=word+1)begin
            check_config(0,64'(word));
            check_config(1,64'(word));
            check_config(64'(LOCAL_BYTES)-64,64'(word));
        end
        for(integer bitpos=12;bitpos<64;bitpos=bitpos+1)begin
            check_config(0,64'd1<<bitpos);
            check_config(0,(64'd1<<bitpos)+64'h806);
        end
        check_config(64'(LOCAL_BYTES),64'h806);
        check_config(64'hffff_ffff_ffff_ffc0,64'h806);
        check_config(64'hffff_ffff_ffff_fc00,64'h80a);
        address=~64'd0;#1;
        if(bad_address || way_valid)$fatal(1,"disabled cache claimed an address or way");

        inputs[0]=0;
        inputs[1]=1;
        inputs[2]=4;
        inputs[3]=7;
        inputs[4]=8;
        inputs[5]=DRAM_BYTES-8;
        inputs[6]=DRAM_BYTES-4;
        inputs[7]=DRAM_BYTES-1;
        inputs[8]=(DRAM_BYTES/8)*8;
        inputs[9]=DRAM_BYTES;
        inputs[10]=SHARED_BASE;
        inputs[11]=SHARED_BASE+8;
        inputs[12]=SHARED_BASE+SHARED_BYTES-8;
        inputs[13]=SHARED_BASE+SHARED_BYTES-4;
        inputs[14]=SHARED_BASE+SHARED_BYTES-1;
        inputs[15]=SHARED_BASE+(SHARED_BYTES/4)*4;
        inputs[16]=SHARED_BASE+SHARED_BYTES;
        inputs[17]=REMOTE_BASE;
        inputs[18]=REMOTE_BASE+OWNER_STRIDE;
        inputs[19]=REMOTE_BASE+2*OWNER_STRIDE;
        inputs[20]=REMOTE_BASE+CORE_STRIDE+3*OWNER_STRIDE+64'(LOCAL_BYTES)-8;
        inputs[21]=REMOTE_BASE+CORE_STRIDE+3*OWNER_STRIDE+64'(LOCAL_BYTES)-4;
        inputs[22]=REMOTE_BASE+CORE_STRIDE+3*OWNER_STRIDE+64'(LOCAL_BYTES);
        inputs[23]=REMOTE_BASE+64'h0000_0001_0000_0000;
        inputs[24]=REMOTE_BASE+2*CORE_STRIDE;
        inputs[25]=64'h3000_0000_0000_0000;
        inputs[26]=64'hffff_ffff_ffff_fffc;
        inputs[27]=64'hffff_ffff_ffff_ffff;
        for(integer line_shift=6;line_shift<=10;line_shift=line_shift+1)
            for(integer set_shift=0;set_shift<=11;set_shift=set_shift+1)
                for(integer ways=1;ways<=4;ways=ways+1)begin
                    line_size=2**line_shift;
                    cache_size=line_size*(2**set_shift)*ways;
                    if((2**set_shift)*ways<=2048 && cache_size<=LOCAL_BYTES)begin
                        encoded_config=3072+256*(ways-1)+16*set_shift+line_shift;
                        end_base=64'(LOCAL_BYTES)-64'(cache_size);
                        check_config(end_base,64'(encoded_config));
                        if(end_base%64'(line_size)!=0)
                            check_config((end_base/64'(line_size))*64'(line_size),64'(encoded_config));
                        active_base=config_base;
                        active_line_shift=config_line_shift;
                        active_set_shift=config_set_shift;
                        active_ways=config_ways;
                        inputs[28]=(64'd2**line_shift)-8;
                        inputs[29]=(64'd2**line_shift)-4;
                        inputs[30]=(64'd2**line_shift)-1;
                        inputs[31]=(64'd2**(line_shift+set_shift))-8;
                        inputs[32]=(64'd2**(line_shift+set_shift))+8;
                        for(integer index=0;index<=32;index=index+1)
                            for(integer selected=0;selected<4;selected=selected+1)begin
                                check_address(inputs[index],0,0,2'(selected));
                                check_address(inputs[index],0,1,2'(selected));
                                check_address(inputs[index],1,1,2'(selected));
                            end
                    end
                end
        $display("PASS: software-cache geometry (%0d LS bytes, %0d configurations, %0d addresses)",
            LOCAL_BYTES,configs,addresses);
        $finish;
    end
endmodule
