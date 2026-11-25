// Lane-wise conversions whenever at least one type is a float. Integer-only
// conversion stays in the simpler integer vector unit.
module strata_float_convert (
    input wire [3:0] source_type, destination_type,
    input wire [255:0] source,
    output wire [255:0] result
);
    function automatic integer width(input [3:0] kind);
        case(kind)
            0:width=64;
            1,3,7:width=32;
            2,4,6,8:width=16;
            default:width=8;
        endcase
    endfunction

    function automatic integer exponent_bits(input [3:0] kind);
        case(kind)
            0:exponent_bits=11;
            1,2:exponent_bits=8;
            6:exponent_bits=5;
            default:exponent_bits=0;
        endcase
    endfunction

    function automatic integer fraction_bits(input [3:0] kind);
        case(kind)
            0:fraction_bits=52;
            1:fraction_bits=23;
            2:fraction_bits=7;
            6:fraction_bits=10;
            default:fraction_bits=0;
        endcase
    endfunction

    function automatic [63:0] low_mask(input integer bits);
        low_mask=64'hffffffffffffffff>>(64-bits);
    endfunction

    function automatic integer leading(input [63:0] significant);
        integer index;
        begin
            leading=0;
            for(index=0;index<64;index=index+1)
                if(significant[index])leading=index;
        end
    endfunction

    function automatic [63:0] round_float(
        input negative, infinity, nan,
        input [63:0] significand,
        input integer power, exponent, fraction
    );
        integer bias,actual_top,highest,cut;
        reg [63:0] sign_bit, exponent_mask, retained, suffix, midpoint, biased;
        begin
            bias=(1<<(exponent-1))-1;
            exponent_mask=low_mask(exponent);
            sign_bit=64'(negative)<<(exponent+fraction);
            highest=leading(significand);
            actual_top=highest+power;
            cut=actual_top<1-bias ? 1-bias-fraction-power : highest-fraction;
            retained=0;
            suffix=0;
            midpoint=0;
            if(cut<=0)retained=significand<<(-cut);
            else if(cut<=64)begin
                retained=significand>>cut;
                suffix=significand^(retained<<cut);
                midpoint=64'b1<<(cut-1);
                if(suffix>midpoint || (suffix==midpoint && retained[0]))retained=retained+1;
            end
            if(nan)round_float=(exponent_mask<<fraction)|(64'b1<<(fraction-1));
            else if(infinity)round_float=sign_bit|(exponent_mask<<fraction);
            else if(significand==0)round_float=sign_bit;
            else if(actual_top<1-bias)round_float=sign_bit|retained;
            else begin
                biased=64'(actual_top+bias);
                if(retained[fraction+1])begin
                    retained=retained>>1;
                    biased=biased+1;
                end
                if(biased>=exponent_mask)round_float=sign_bit|(exponent_mask<<fraction);
                else round_float=sign_bit|(biased<<fraction)|(retained&low_mask(fraction));
            end
        end
    endfunction

    function automatic [63:0] to_integer(
        input negative, infinity, nan,
        input [63:0] significand,
        input integer power, destination_width,
        input signed_destination
    );
        reg [63:0] limit, magnitude;
        begin
            limit=signed_destination ?
                (negative ? 64'b1<<(destination_width-1) : low_mask(destination_width-1)) :
                low_mask(destination_width);
            if(nan || (negative && !signed_destination) || (!infinity && significand==0))
                magnitude=0;
            else if(infinity || leading(significand)+power>=destination_width)
                magnitude=limit;
            else if(power<0)begin
                magnitude=significand>>(-power);
                if(magnitude>limit)magnitude=limit;
            end else begin
                magnitude=significand<<power;
                if(magnitude>limit)magnitude=limit;
            end
            to_integer=(negative ? -magnitude : magnitude) & low_mask(destination_width);
        end
    endfunction

    function automatic [63:0] convert(input [63:0] raw, input [3:0] src,dst);
        integer src_width, src_exp, dst_exp, src_frac, dst_frac, power;
        reg [63:0] bits, exp_mask, biased_exponent, fraction, significant;
        reg negative, infinity, nan;
        begin
            src_width=width(src);
            src_exp=exponent_bits(src);
            dst_exp=exponent_bits(dst);
            src_frac=fraction_bits(src);
            dst_frac=fraction_bits(dst);
            bits=raw & low_mask(src_width);
            infinity=0;
            nan=0;
            if(src_exp==0)begin
                negative=(src>=3 && src<=5) && bits[src_width-1];
                significant=negative ? (-bits)&low_mask(src_width) : bits;
                power=0;
            end else begin
                negative=bits[src_width-1];
                exp_mask=low_mask(src_exp);
                biased_exponent=(bits>>src_frac)&exp_mask;
                fraction=bits&low_mask(src_frac);
                infinity=biased_exponent==exp_mask && fraction==0;
                nan=biased_exponent==exp_mask && fraction!=0;
                significant=fraction|(biased_exponent==0 ? 64'b0 : 64'b1<<src_frac);
                power=(biased_exponent==0 ? 1 : int'(biased_exponent))-
                      ((1<<(src_exp-1))-1)-src_frac;
            end
            if(dst_exp==0)
                convert=to_integer(negative,infinity,nan,significant,power,width(dst),dst>=3 && dst<=5);
            else convert=round_float(negative,infinity,nan,significant,power,dst_exp,dst_frac);
        end
    endfunction

    wire [255:0] as64, as32, as16;
    wire [127:0] as8;
    wire [6:0] source_width=7'(width(source_type));
    wire [6:0] destination_width=7'(width(destination_type));
    // At least one side is a float, so at most 16 destination lanes have
    // source elements. More narrow integer lanes are filled with zero.
    for(genvar i=0;i<16;i=i+1)begin:lanes
        localparam integer INDEX=i;
        localparam integer RESULT_BITS=INDEX<4 ? 64 : INDEX<8 ? 32 : 16;
        wire [RESULT_BITS-1:0] element=INDEX*source_width<256 ?
            RESULT_BITS'(convert(64'(source>>(INDEX*source_width)),source_type,destination_type)) :
            RESULT_BITS'(0);
        if(INDEX<4)begin:double_word
            assign as64[INDEX*64 +:64]=element;
        end
        if(INDEX<8)begin:word
            assign as32[INDEX*32 +:32]=element[31:0];
        end
        assign as16[i*16 +:16]=element[15:0];
        assign as8[i*8 +:8]=element[7:0];
    end
    assign result=destination_width==64 ? as64 : destination_width==32 ? as32 :
                  destination_width==16 ? as16 : {128'b0,as8};
endmodule
