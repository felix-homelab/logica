// SPDX-License-Identifier: Apache-2.0
//
// The words from the word clock (125 MHz) to the stream core's clock (100 MHz): a FIFO of
// 2^AW places in block RAM, its two pointers crossing as Gray code through two registers each,
// so that each side sees the other's pointer late, never early: the writer never overwrites a
// word not yet read, the reader never reads one not yet written.
//
// What does not fit is counted, not lost unseen. A word that finds the FIFO full is dropped and
// counted; the next place that comes free takes a mark instead of a word (bit 32 set, bits
// 31:0 the words dropped, the word of that clock included if one came, as it gives up its
// place to the mark). The reader sees the mark in order with the words: the block in work
// ends, and the next one says that samples were dropped before it, and the jump in its first
// sample's index says how many (rtl/plain_blocks.v). `lost` counts every word dropped since the
// design was loaded, on the word clock.
//
// While `w_active` is low nothing is written and drops not yet marked are forgotten: they
// came after the capture's last word. The reader's side is FWFT: `r_valid` with `r_data` is
// the next entry, taken in a clock with `r_take`. `r_empty`: nothing is in the FIFO, as far
// as the reader can see.

`default_nettype none

module word_fifo #(
    parameter AW = 11           // 2^AW places: 2,048, 8 us of words at 250 MB/s
) (
    input  wire        clk_w,
    input  wire        w_active,
    input  wire        w_valid,
    input  wire [31:0] w_data,
    output reg  [31:0] lost = 32'd0,

    input  wire        clk_r,
    output reg         r_valid = 1'b0,
    output reg  [32:0] r_data = 33'd0,
    input  wire        r_take,
    output wire        r_empty
);

    reg [32:0] places [0:(1 << AW) - 1];

    function [AW:0] gray(input [AW:0] value);
        gray = value ^ (value >> 1);
    endfunction

    reg  [AW:0] r_gray = {(AW + 1){1'b0}};  // the reader's, below

    // ---- the writer ----
    reg  [AW:0] w_bin = {(AW + 1){1'b0}};
    reg  [AW:0] w_gray = {(AW + 1){1'b0}};
    reg  [AW:0] r_gray_met = {(AW + 1){1'b0}};
    reg  [AW:0] r_gray_seen = {(AW + 1){1'b0}};
    reg  [31:0] owed = 32'd0;       // words dropped, not yet marked
    // full: the writer is a whole round ahead of what it has seen of the reader
    wire        full = w_gray == {~r_gray_seen[AW:AW-1], r_gray_seen[AW-2:0]};
    wire        mark = w_active && !full && owed != 32'd0;
    wire        put = mark || w_active && !full && w_valid;
    wire [AW:0] w_bin_next = w_bin + 1'b1;

    always @(posedge clk_w) begin
        r_gray_met <= r_gray;
        r_gray_seen <= r_gray_met;
        if (put) begin
            places[w_bin[AW-1:0]] <= mark ? {1'b1, owed + (w_valid ? 32'd1 : 32'd0)}
                                          : {1'b0, w_data};
            w_bin <= w_bin_next;
            w_gray <= gray(w_bin_next);
        end
        if (!w_active || mark) owed <= 32'd0;
        else if (w_valid && full && owed != 32'hFFFF_FFFF) owed <= owed + 32'd1;
        if (w_active && w_valid && (full || mark)) lost <= lost + 32'd1;
    end

    // ---- the reader: the RAM's word into `q`, then into `r_data` ----
    reg  [AW:0] r_bin = {(AW + 1){1'b0}};
    reg  [AW:0] w_gray_met = {(AW + 1){1'b0}};
    reg  [AW:0] w_gray_seen = {(AW + 1){1'b0}};
    reg  [32:0] q = 33'd0;
    reg         q_valid = 1'b0;
    wire        none = r_gray == w_gray_seen;      // nothing in the RAM that is not fetched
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
