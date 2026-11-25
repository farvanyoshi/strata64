// The architecture first rounds to binary32, then rounds normal numbers
// to 13 significant bits. If the second round overflows, retain the first.
function automatic [31:0] quantize_approximation(input [31:0] raw);
    reg [20:0] upper, rounded;
    reg increment;
    begin
        upper=raw[31:11];
        increment=raw[10] && ((|raw[9:0]) || upper[0]);
        rounded=upper+21'(increment);
        if(raw[30:23]==0 || raw[30:23]==255 || rounded[19:12]==255)
            quantize_approximation=raw;
        else quantize_approximation={rounded,11'b0};
    end
endfunction
