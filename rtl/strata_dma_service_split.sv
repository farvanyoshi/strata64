// Split one packed DMA service slice into byte masked local SRAM writes.
// Slots 0..3 address banks 0..3. Slots 4..7 are the optional second rows.
module strata_dma_service_split (
    input wire valid,
    input wire [63:0] address,
    input wire [5:0] count,
    input wire [255:0] data,
    output wire [511:0] write_address,write_data,
    output wire [63:0] write_mask
);
    wire [63:0] first_word={address[63:3],3'b0};
    wire [319:0] aligned={64'b0,data}<<{address[2:0],3'b0};
    wire [39:0] active_bytes=valid && count<=32 ?
        ((40'h00ffffffff>>(6'd32-count))<<address[2:0]) : 40'b0;
    for(genvar bank=0;bank<4;bank=bank+1)begin:bank_ports
        wire [1:0] index=2'(bank)-address[4:3];
        assign write_address[bank*64 +:64]=first_word+{59'b0,index,3'b0};
        assign write_data[bank*64 +:64]=aligned[index*64 +:64];
        assign write_mask[bank*8 +:8]=active_bytes[index*8 +:8];
        assign write_address[(bank+4)*64 +:64]=first_word+64'd32;
        assign write_data[(bank+4)*64 +:64]=aligned[319:256];
        assign write_mask[(bank+4)*8 +:8]=index==0 ? active_bytes[39:32] : 8'b0;
    end
endmodule
