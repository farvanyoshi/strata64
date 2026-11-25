// The fetched X path registers this result on issue and writes at issue + 2.
module strata_x_integer (
    input wire [2:0] op,
    input wire [63:0] a,b,
    output reg [63:0] result
);
    // HMIX uses a carry-propagating product; CLMUL uses coefficients in GF(2).
    wire [63:0] hash_input=a^b;
    wire [127:0] hash_product=hash_input*64'h9e3779b97f4a7c15;
    wire [126:0] terms [0:63];
    wire [127:0] polynomial;
    assign polynomial[127]=0;
    for(genvar row=0;row<64;row=row+1)begin:products
        assign terms[row]=b[row] ? (127'(a)<<row) : 127'b0;
    end
    for(genvar power=0;power<127;power=power+1)begin:coefficients
        wire [63:0] terms_at_power;
        for(genvar row=0;row<64;row=row+1)begin:coeff
            assign terms_at_power[row]=terms[row][power];
        end
        assign polynomial[power]=^terms_at_power;
    end

    wire [63:0] extracted,deposited;
    strata_mask_permute permutation(.source(a),.mask(b),.extracted(extracted),.deposited(deposited));
    always @* begin
        case(op)
            1:result=hash_product[127:64]^hash_product[63:0];
            2:result=polynomial[63:0];
            3:result=polynomial[127:64];
            4:result=extracted;
            5:result=deposited;
            default:result=0;
        endcase
    end
endmodule
