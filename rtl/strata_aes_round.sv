// One 128-bit AES state in column-major byte order, starting at the LSB.
// Two such units process a vector in parallel. Key expansion is external.
module strata_aes_round (
    input wire clk, enable,
    input wire inverse, last,
    input wire [127:0] state, key,
    output reg [127:0] result
);
    localparam [2047:0] SBOX = {
        128'h637c777bf26b6fc53001672bfed7ab76,
        128'hca82c97dfa5947f0add4a2af9ca472c0,
        128'hb7fd9326363ff7cc34a5e5f171d83115,
        128'h04c723c31896059a071280e2eb27b275,
        128'h09832c1a1b6e5aa0523bd6b329e32f84,
        128'h53d100ed20fcb15b6acbbe394a4c58cf,
        128'hd0efaafb434d338545f9027f503c9fa8,
        128'h51a3408f929d38f5bcb6da2110fff3d2,
        128'hcd0c13ec5f974417c4a77e3d645d1973,
        128'h60814fdc222a908846eeb814de5e0bdb,
        128'he0323a0a4906245cc2d3ac629195e479,
        128'he7c8376d8dd54ea96c56f4ea657aae08,
        128'hba78252e1ca6b4c6e8dd741f4bbd8b8a,
        128'h703eb5664803f60e613557b986c11d9e,
        128'he1f8981169d98e949b1e87e9ce5528df,
        128'h8ca1890dbfe6426841992d0fb054bb16
    };

    function automatic [7:0] inverse_affine(input [7:0] value);
        inverse_affine={value[6:0],value[7]} ^ {value[4:0],value[7:5]} ^
                       {value[1:0],value[7:2]} ^ 8'h05;
    endfunction

    function automatic [7:0] substitute(input [7:0] value, input inv);
        reg [7:0] index, forward;
        begin
            // S = affine(inv_gf(x)), so S^-1 = affine^-1(S(affine^-1(x))).
            index=inv ? inverse_affine(value) : value;
            forward=SBOX[{~index,3'b0} +:8];
            substitute=inv ? inverse_affine(forward) : forward;
        end
    endfunction

    wire [127:0] shifted, mixed;
    reg [127:0] shifted_stage, key_stage;
    reg inverse_stage, last_stage, mix_valid;
    for(genvar column=0;column<4;column=column+1)begin:columns
        for(genvar row=0;row<4;row=row+1)begin:rows
            localparam integer FORWARD=4*((column+row)%4)+row;
            localparam integer BACKWARD=4*((column+4-row)%4)+row;
            wire [7:0] source=inverse ? state[BACKWARD*8 +:8] : state[FORWARD*8 +:8];
            assign shifted[(4*column+row)*8 +:8]=substitute(source,inverse);
        end
        assign mixed[column*32 +:32]=mix_column(shifted_stage[column*32 +:32],inverse_stage);
    end

    function automatic [7:0] xtime(input [7:0] value);
        xtime={value[6:0],1'b0} ^ (value[7] ? 8'h1b : 8'b0);
    endfunction

    function automatic [31:0] mix_column(input [31:0] in_bytes, input inv);
        reg [7:0] a,b,c,d,u,v,parity;
        begin
            {d,c,b,a}=in_bytes;
            // The inverse matrix factors into the forward matrix after
            // adding 4*(a^c) to both a/c and 4*(b^d) to both b/d.
            u=inv ? xtime(xtime(a^c)) : 8'b0;
            v=inv ? xtime(xtime(b^d)) : 8'b0;
            a=a^u; b=b^v; c=c^u; d=d^v;
            parity=a^b^c^d;
            mix_column={d^parity^xtime(d^a),c^parity^xtime(c^d),
                        b^parity^xtime(b^c),a^parity^xtime(a^b)};
        end
    endfunction

    always @(posedge clk)begin
        mix_valid<=enable;
        if(enable)begin
            shifted_stage<=shifted;
            key_stage<=key;
            inverse_stage<=inverse;
            last_stage<=last;
        end
        if(mix_valid)result<=key_stage ^ (last_stage ? shifted_stage : mixed);
    end
endmodule
