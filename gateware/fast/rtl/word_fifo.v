// SPDX-License-Identifier: Apache-2.0
//
// The words from the word clock (125 MHz) to the stream core's clock (100 MHz): a FIFO of
// 2^AW places in block RAM, its two pointers crossing as Gray code through two registers each,
// so that each side sees the other's pointer late, never early: the writer never overwrites a
// word not yet read, the reader never reads one not yet written.
//
// What does not fit is dropped in whole blocks, and counted, never lost unseen. The words come
// in blocks of BLOCK (a plain block's 250 words of samples, rtl/plain_blocks.v): the writer
// counts where in its block each word is, as the reader's blocks will be cut. A block is
// written only if, as its first word comes, the FIFO has room for all of it; otherwise every
// word of it is dropped and counted. Once a dropped block's last word has gone (or between
// blocks, in a clock without a word) a mark takes one place instead (bit 32 set, bits 31:0 the
// words dropped since the last mark). The reader sees the mark between two blocks, and the next
// block says that samples were dropped before it, the jump in its first sample's index how many
// (rtl/plain_blocks.v). So a drop never cuts a block short: every block the link carries is
// whole, and a drop costs the link no time. (Before, a word that found the FIFO full was dropped
// alone and its mark ended the block in work early; a block of a few words then took as long
// on the link as a full one, and with little to spare the drops fed themselves, issue #208.)
// While a mark is owed the next block is dropped too, so the mark always comes before it.
//
// The room is judged from the reader's pointer as the writer last saw it, a few clocks late, so
// it is never more than there is; with the room asked for a block and 4 places to spare, a word
// of a block that was begun never finds the FIFO full. `overrun` would say that it did (for the
// testbench; the words would be counted, but the blocks would no longer be cut where the
// writer counts them).
//
// While `w_active` is low nothing is written, the place in the block goes back to the first
// and drops not yet marked are forgotten: they came after the capture's last word. `lost`
// counts every word dropped since the design was loaded, on the word clock. The reader's side
// is FWFT: `r_valid` with `r_data` is the next entry, taken in a clock with `r_take`.
// `r_empty`: nothing is in the FIFO, as far as the reader can see.

`default_nettype none

module word_fifo #(
    parameter AW = 11,          // 2^AW places: 2,048, 8 us of words at 250 MB/s
    parameter BLOCK = 250       // the words of a block, which are kept or dropped together
) (
    input  wire        clk_w,
    input  wire        w_active,
    input  wire        w_valid,
    input  wire [31:0] w_data,
    output reg  [31:0] lost = 32'd0,
    output reg         overrun = 1'b0,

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

    function [AW:0] binary(input [AW:0] value);
        integer i;
        begin
            binary[AW] = value[AW];
            for (i = AW - 1; i >= 0; i = i - 1) binary[i] = binary[i + 1] ^ value[i];
        end
    endfunction

    reg  [AW:0] r_gray = {(AW + 1){1'b0}};  // the reader's, below

    // ---- the writer ----
    localparam [AW:0] MOST_USED = (1 << AW) - BLOCK - 4;  // a block may begin up to this
    reg  [AW:0] w_bin = {(AW + 1){1'b0}};
    reg  [AW:0] w_gray = {(AW + 1){1'b0}};
    reg  [AW:0] r_gray_met = {(AW + 1){1'b0}};
    reg  [AW:0] r_gray_seen = {(AW + 1){1'b0}};
    reg  [AW:0] r_bin_seen = {(AW + 1){1'b0}};
    reg  [AW:0] used_seen = {(AW + 1){1'b0}};  // places taken, as last seen: never fewer than now, less a word
    reg  [31:0] owed = 32'd0;       // words dropped, not yet marked
    reg  [8:0]  at = 9'd0;          // the place in its block of the next word
    reg         skipping = 1'b0;    // the block under way is dropped
    // full: the writer is a whole round ahead of what it has seen of the reader
    wire        full = w_gray == {~r_gray_seen[AW:AW-1], r_gray_seen[AW-2:0]};
    wire        first = at == 9'd0;
    wire        last = at == BLOCK - 1;
    wire        drop_block = owed != 32'd0 || used_seen > MOST_USED;
    wire        drop = first ? drop_block : skipping;
    wire        write_word = w_active && w_valid && !drop && !full;
    // a mark once a dropped block's last word has gone, or between blocks without a word
    wire        mark = w_active && !full
                       && (w_valid ? drop && last : first && owed != 32'd0);
    wire        put = mark || write_word;
    wire [AW:0] w_bin_next = w_bin + 1'b1;

    always @(posedge clk_w) begin
        r_gray_met <= r_gray;
        r_gray_seen <= r_gray_met;
        r_bin_seen <= binary(r_gray_seen);
        used_seen <= w_bin - r_bin_seen;
        if (put) begin
            places[w_bin[AW-1:0]] <= mark ? {1'b1, owed + (w_valid ? 32'd1 : 32'd0)}
                                          : {1'b0, w_data};
            w_bin <= w_bin_next;
            w_gray <= gray(w_bin_next);
        end
        if (!w_active) begin
            owed <= 32'd0;
            at <= 9'd0;
            skipping <= 1'b0;
        end else begin
            if (mark) owed <= 32'd0;
            else if (w_valid && (drop || full) && owed != 32'hFFFF_FFFF) owed <= owed + 32'd1;
            if (w_valid) begin
                at <= last ? 9'd0 : at + 9'd1;
                if (first) skipping <= drop_block;
                if (drop || full) lost <= lost + 32'd1;
                if (!drop && full) overrun <= 1'b1;
            end
        end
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
