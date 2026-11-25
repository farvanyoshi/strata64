// Three compute stages. The fetched X path publishes at issue + 4.
module strata_sha256 (
    input wire clk, enable, schedule,
    input wire [255:0] left, right,
    output reg [255:0] result
);
    function automatic [31:0] rotate(input [31:0] n, input integer places);
        rotate=(n>>places) | (n<<(32-places));
    endfunction

    function automatic [255:0] compress(input [255:0] state, input [31:0] kw);
        reg [31:0] a,b,c,d,e,f,g,h,first,second;
        begin
            {h,g,f,e,d,c,b,a}=state;
            first=h+(rotate(e,6)^rotate(e,11)^rotate(e,25))+((e&f)^(~e&g))+kw;
            second=(rotate(a,2)^rotate(a,13)^rotate(a,22))+((a&b)^(a&c)^(b&c));
            compress={g,f,e,d+first,c,b,a,first+second};
        end
    endfunction

    function automatic [31:0] lower0(input [31:0] w);
        lower0=rotate(w,7)^rotate(w,18)^(w>>3);
    endfunction

    function automatic [31:0] lower1(input [31:0] w);
        lower1=rotate(w,17)^rotate(w,19)^(w>>10);
    endfunction

    // Generate two independent new words and slide the window by two.
    function automatic [511:0] append_pair(input [511:0] window);
        reg [31:0] lower,upper;
        begin
            lower=lower1(window[14*32 +:32])+window[9*32 +:32]+
                   lower0(window[1*32 +:32])+window[0*32 +:32];
            upper=lower1(window[15*32 +:32])+window[10*32 +:32]+
                   lower0(window[2*32 +:32])+window[1*32 +:32];
            append_pair={upper,lower,window[511:64]};
        end
    endfunction

    reg [1:0] valid, is_schedule;
    reg [31:0] kw1;
    reg [255:0] compression1,compression2;
    wire [511:0] expanded1,expanded2;
    reg [511:0] window1,window2;
    wire [255:0] schedule_words=256'(append_pair(window2)>>256);
    assign expanded1=append_pair({right,left});
    assign expanded2=append_pair(append_pair(window1));

    always @(posedge clk)begin
        valid<={valid[0],enable};
        is_schedule<={is_schedule[0],schedule};
        if(enable)begin
            if(schedule)window1<=expanded1;
            else begin
                compression1<=compress(left,right[31:0]);
                kw1<=right[63:32];
            end
        end
        if(valid[0])begin
            if(is_schedule[0])window2<=expanded2;
            else compression2<=compress(compression1,kw1);
        end
        if(valid[1])result<=is_schedule[1] ? schedule_words : compression2;
    end
endmodule
