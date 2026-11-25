// Derived widths for a binary IEEE format. The top of the retained window
// sits below one carry bit and above every bit of an exact significand product.
localparam integer SIGNIFICAND=FRACTION+1;
localparam integer PRODUCT_WIDTH=2*SIGNIFICAND;
localparam integer MAGNITUDE=PRODUCT_WIDTH+8, WINDOW_TOP=MAGNITUDE-2;
localparam integer POWER=EXPONENT+4, SUM_WIDTH=MAGNITUDE+POWER+1;
localparam [WIDTH-2:0] INFINITY_BITS={{EXPONENT{1'b1}}, {FRACTION{1'b0}}};
localparam [WIDTH-1:0] QUIET_NAN={1'b0, {EXPONENT{1'b1}}, 1'b1, {(FRACTION-1){1'b0}}};
