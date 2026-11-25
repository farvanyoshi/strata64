// The high operand contributes only bytes 8 and 9. A later terminator
// cannot make an overlong input valid.
function automatic [67:0] leb128_decode(input [79:0] bytes);
    reg [63:0] value;
    reg [3:0] length;
    integer index;
    begin
        value=0;
        length=0;
        for(index=0;index<9;index=index+1)begin
            if(length==0)begin
                value[index*7 +:7]=bytes[index*8 +:7];
                if(!bytes[index*8+7])length=4'(index+1);
            end
        end
        if(length==0 && bytes[79:73]==0)begin
            value[63]=bytes[72];
            length=10;
        end
        leb128_decode={length,value};
    end
endfunction

function automatic [3:0] leb128_encoded_length(input [63:0] number);
    integer index;
    begin
        leb128_encoded_length=(|number[63:56]) ? 4'd0 : 4'd1;
        if(leb128_encoded_length!=0)
            for(index=1;index<8;index=index+1)
                if((number>>(index*7))!=0)leb128_encoded_length=4'(index+1);
    end
endfunction

function automatic [63:0] leb128_encode(input [55:0] number, input [3:0] length);
    integer index;
    begin
        leb128_encode=0;
        for(index=0;index<8;index=index+1)
            if(4'(index)<length)
                leb128_encode[index*8 +:8]={4'(index+1)<length,number[index*7 +:7]};
    end
endfunction
