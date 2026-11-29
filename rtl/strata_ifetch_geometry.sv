// Validate an instruction staging request for a contiguous installed image.
// Occupied code is the prefix below occupied_end_words. The caller checks
// privilege, operands, tags and leases and retains all executable permissions.
module strata_ifetch_geometry #(
    parameter integer CODE_WORDS=32768
) (
    input wire [63:0] source,destination,bytes,
    input wire [31:0] occupied_end_words,
    output wire bad_size,bad_address,occupied,
    output wire [63:0] fault_address
);
    localparam [64:0] CODE_BYTES=65'(CODE_WORDS) << 2;

    wire external_source;
    strata_dma_list_target source_range(
        .address(source),.block_bytes(bytes),.valid(external_source)
    );

    // A well-formed remote-local source decodes, then fails the ifetch space
    // restriction at the destination. A malformed source faults at its own
    // address. Use the reference fabric's two cores and 512 KiB local store.
    wire [64:0] remote_end={33'b0,source[31:0]}+{1'b0,bytes};
    wire remote_source=source[63:60]==4'd2 && source[59:48]<12'd2 &&
        source[45:32]==14'd0 && remote_end<=65'd524288;
    wire source_decodes=external_source || remote_source;
    wire [64:0] destination_end={1'b0,destination}+{1'b0,bytes};
    wire destination_ok=destination[1:0]==2'b00 && bytes[1:0]==2'b00 &&
        destination_end<=CODE_BYTES;
    wire [64:0] occupied_end={31'b0,occupied_end_words,2'b00};

    assign bad_size=bytes>64'd16777216;
    wire check_range=bytes!=64'd0 && !bad_size;
    assign bad_address=check_range && (!external_source || !destination_ok);
    assign occupied=check_range && !bad_address && {1'b0,destination}<occupied_end;
    // Size failures have no fault address. The caller sets the address-valid
    // bit only for bad_address or occupied.
    assign fault_address=bad_address ? (source_decodes ? destination : source) :
        (occupied ? destination : 64'd0);
endmodule
