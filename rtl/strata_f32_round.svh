    // Exact integer significands, scaled by 2^e.
    function automatic signed [10:0] scale(input [7:0] exponent);
        scale = (exponent == 0 ? 11'sd1 : $signed({3'b0,exponent})) - 11'sd150;
    endfunction
    function automatic [5:0] leading48(input [47:0] n);
        integer bit_index;
        begin
            leading48 = 0;
            for(bit_index=0;bit_index<48;bit_index=bit_index+1)
                if(n[bit_index]) leading48 = 6'(bit_index);
        end
    endfunction

    // Keep the leading bit at position 54 (55 is carry) and jam discarded
    // bits into bit 0. Both terms remain exact for exponent differences <= 7,
    // which includes every cancellation that can remove more than one top bit.
    // When jamming is needed, the larger term has at least seven low zero bits. The
    // jammed bit then preserves the side of each rounding midpoint after
    // either addition or subtraction.
    function automatic [55:0] align(
        input [47:0] sig,
        input [5:0] leading,
        input signed [10:0] difference
    );
        reg [55:0] normalized, shifted;
        begin
            normalized = {8'b0,sig} << (6'd54-leading);
            if(difference == 0) align = normalized;
            else if(difference >= 56) align = {55'b0,|sig};
            else begin
                shifted = normalized >> difference[5:0];
                align = {shifted[55:1], shifted[0] |
                         (normalized != (shifted << difference[5:0]))};
            end
        end
    endfunction

    function automatic [31:0] pack(
        input negative,
        input [55:0] n,
        input signed [10:0] base_scale
    );
        integer top, bit_index, exponent, cut;
        reg [55:0] kept, residue, midpoint;
        begin
            top = 0;
            for(bit_index=0;bit_index<56;bit_index=bit_index+1)
                if(n[bit_index]) top = bit_index;
            exponent = int'(base_scale) + top;
            // Normal: keep the top 24 bits. Subnormal: round at 2^-149.
            cut = exponent >= -126 ? top-23 : -149-int'(base_scale);
            kept = 0;
            residue = 0;
            midpoint = 0;
            if(cut <= 0) kept = n << (-cut);
            else if(cut <= 56) begin
                kept = n >> cut;
                residue = n ^ (kept << cut);
                midpoint = 56'd1 << (cut-1);
                if(residue > midpoint || (residue == midpoint && kept[0])) kept = kept+1;
            end
            if(n == 0) pack = {negative,31'b0};
            else if(exponent < -126) pack = {negative,7'b0,kept[23:0]};
            else begin
                if(kept[24]) begin
                    kept = kept >> 1;
                    exponent = exponent+1;
                end
                if(exponent > 127) pack = {negative,8'hff,23'b0};
                else pack = {negative,8'(exponent+127),kept[22:0]};
            end
        end
    endfunction
