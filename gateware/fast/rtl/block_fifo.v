// SPDX-License-Identifier: Apache-2.0
//
// Whole blocks from the word clock (125 MHz, gateware/packer/rtl/word_packer.v) to the stream
// core's clock: a FIFO of 2^AW words in block RAM, its two pointers crossing as Gray code through
// two registers each, as rtl/word_fifo.v's. It drops nothing: the writer asks first. `w_room`
// says that a whole block (256 words) and some fit, judged from the reader's pointer as the
// writer last saw it, a few clocks late, so never more room than there is; the packer begins a
// block only then and writes it without a pause. `overrun` would say that a word found the FIFO
// full (for the testbench). The reader's side is FWFT: `r_valid` with `r_data` is the next word,
// taken in a clock with `r_take`; `r_empty`: nothing in the FIFO as far as the reader can see.

`default_nettype none

module block_fifo #(
    parameter AW = 11               // 2^AW places: 2,048, eight blocks
) (
    input  wire        clk_w,
    input  wire        w_valid,
    input  wire [31:0] w_data,
    output reg         w_room = 1'b0,
    output reg         overrun = 1'b0,

    input  wire        clk_r,
    output reg         r_valid = 1'b0,
    output reg  [31:0] r_data = 32'd0,
    input  wire        r_take,
    output wire        r_empty
);

    reg [31:0] places [0:(1 << AW) - 1];

    function [AW:0] gray(input [AW:0] value);
        gray = value ^ (value >> 1);
    endfunction

    function [AW:0] binary(input [AW:0] value);
        integer i;
        begin
            binary[AW] = value[AW];
            for (i = AW - 1; i >= 0; i = i - 1) binary[i] = binary[i + 1] ^ value[i];
        end
    endfunction

    reg  [AW:0] r_gray = {(AW + 1){1'b0}};  // the reader's, below

    // ---- the writer ----
    // a block may begin while at most this many places are taken: 256 words, the 3 the packer
    // may still have on their way, and some
    localparam [AW:0] MOST_USED = (1 << AW) - 256 - 8;
    reg  [AW:0] w_bin = {(AW + 1){1'b0}};
    reg  [AW:0] w_gray = {(AW + 1){1'b0}};
    reg  [AW:0] r_gray_met = {(AW + 1){1'b0}};
    reg  [AW:0] r_gray_seen = {(AW + 1){1'b0}};
    reg  [AW:0] r_bin_seen = {(AW + 1){1'b0}};
    wire        full = w_gray == {~r_gray_seen[AW:AW-1], r_gray_seen[AW-2:0]};
    wire [AW:0] w_bin_next = w_bin + 1'b1;
    always @(posedge clk_w) begin
        r_gray_met <= r_gray;
        r_gray_seen <= r_gray_met;
        r_bin_seen <= binary(r_gray_seen);
        w_room <= w_bin - r_bin_seen <= MOST_USED;
        if (w_valid && !full) begin
            places[w_bin[AW-1:0]] <= w_data;
            w_bin <= w_bin_next;
            w_gray <= gray(w_bin_next);
        end
        if (w_valid && full) overrun <= 1'b1;
    end

    // ---- the reader: the RAM's word into `q`, then into `r_data` ----
    reg  [AW:0] r_bin = {(AW + 1){1'b0}};
    reg  [AW:0] w_gray_met = {(AW + 1){1'b0}};
    reg  [AW:0] w_gray_seen = {(AW + 1){1'b0}};
    reg  [31:0] q = 32'd0;
    reg         q_valid = 1'b0;
    wire        none = r_gray == w_gray_seen;
    wire        out_free = !r_valid || r_take;
    wire        q_moves = q_valid && out_free;
    wire        fetch = !none && (!q_valid || q_moves);
    wire [AW:0] r_bin_next = r_bin + 1'b1;
    assign r_empty = none && !q_valid && !r_valid;

    always @(posedge clk_r) begin
        w_gray_met <= w_gray;
        w_gray_seen <= w_gray_met;
        if (fetch) begin
            q <= places[r_bin[AW-1:0]];
            r_bin <= r_bin_next;
            r_gray <= gray(r_bin_next);
        end
        if (q_moves) r_data <= q;
        if (q_moves) r_valid <= 1'b1;
        else if (r_take) r_valid <= 1'b0;
        if (fetch) q_valid <= 1'b1;
        else if (q_moves) q_valid <= 1'b0;
    end

endmodule

`default_nettype wire
