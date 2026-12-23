// SPDX-License-Identifier: Apache-2.0
//
// The packed blocks (gateware/packer/rtl/word_packer.v, through rtl/block_fifo.v) to the stream
// core, word by word, on the core's clock: they are whole and checked already, so this only
// counts 256 words to a block and says which is a block's last (gateware/stream/rtl/
// stream_core.v, WORDS = 1). `lost` is high for a clock when a block's first word says that
// samples were dropped before it (flag bit 4), for the probe. In `rst` (the core's `restart`)
// every word that comes is taken and thrown away, and the count starts at a block's first.

`default_nettype none

module block_pass (
    input  wire        clk,
    input  wire        rst,
    input  wire        in_valid,
    input  wire [31:0] in_data,
    output wire        in_take,
    output reg         lost = 1'b0,
    output wire        out_valid,
    output wire [31:0] out_word,
    output wire        out_end,
    input  wire        out_ready
);

    reg [7:0] at = 8'd0;

    assign out_valid = !rst && in_valid;
    assign out_word = in_data;
    assign out_end = at == 8'd255;
    assign in_take = rst ? in_valid : in_valid && out_ready;

    always @(posedge clk) begin
        lost <= 1'b0;
        if (rst) begin
            at <= 8'd0;
        end else if (in_valid && out_ready) begin
            at <= at + 8'd1;
            if (at == 8'd0 && in_data[4]) lost <= 1'b1;
        end
    end

endmodule

`default_nettype wire
