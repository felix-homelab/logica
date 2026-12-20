// SPDX-License-Identifier: Apache-2.0
//
// Makes plain blocks of the packed stream (devices/fnirsi-dla/docs/packed-stream.md, "A
// block") from the words of samples that come out of rtl/word_fifo.v, on the stream core's
// clock, and hands them to the core word by word, as a packer would (gateware/stream/rtl/
// stream_core.v with WORDS = 1). No packer and no runs: every block is plain, K = 32 / LANES
// samples to a word, 250 words of samples and so 250 K samples to a full block (1,000 at 8
// lanes).
//
// The block goes out as it fills, with no buffer of its own: its header (mark, version, flags,
// number, the first sample's index) when its first word of samples is there, then each word of
// samples as it comes, then the count of words and samples and the CRC-32 of all before it,
// worked out on the way. The core's two buffers of 256 words take it as it comes.
//
// - A mark from the FIFO (words it dropped) comes between two blocks: the FIFO drops whole
//   blocks of 250 words, counted as this cuts them (rtl/word_fifo.v). The next block has flag
//   bit 4 (samples dropped before it), and its first sample's index is the dropped words'
//   samples further on, so the host learns where and how many. `lost` is high for a clock when
//   a mark is taken. A mark in the middle of a block, which that FIFO never makes, would end
//   the block in work early, the words left 0, as the layout says for words not used.
// - `finish` (a clock long, the core's `ending`, once nothing is left on the way to here):
//   the block in work ends as it is, and then an empty block with flag bit 3 goes as the
//   capture's last. The header has gone before the end is known, so the last block is always
//   a block of its own, with no samples, as the packer's is when a stop finds nothing in work.
// - `rst` (the core's `restart`): everything from the start, the FIFO's words taken and
//   dropped, the block number and the index at 0.

`default_nettype none

module plain_blocks #(
    parameter LANES = 8,        // 4, 8, 16 or 32
    parameter MODES = 0         // 1: the width from `width`, held between a reset and the next
) (
    input  wire        clk,
    // with MODES = 1, the blocks' width code (0: 8 lanes, 1: 16, 2: 32, 3: 4); else unused
    input  wire [1:0]  width,
    input  wire        rst,
    input  wire        finish,
    // the FIFO's side (FWFT): a word of samples, or with bit 32 a mark of words dropped
    input  wire        in_valid,
    input  wire [32:0] in_data,
    output wire        in_take,
    output reg         lost = 1'b0,
    // the blocks, word by word; out_end marks a block's last word
    output wire        out_valid,
    output reg  [31:0] out_word,
    output wire        out_end,
    input  wire        out_ready
);

    localparam [1:0] WIDTH_CODE = LANES == 8 ? 2'd0 : LANES == 16 ? 2'd1 : LANES == 32 ? 2'd2 : 2'd3;
    // K = 2^k_log2 samples to a word
    wire [1:0] width_code = MODES != 0 ? width : WIDTH_CODE;
    wire [1:0] k_log2 = width_code == 2'd3 ? 2'd3 : width_code == 2'd0 ? 2'd2 : width_code == 2'd1 ? 2'd1 : 2'd0;
    localparam [7:0] LAST_SAMPLE_WORD = 8'd253;

    localparam IDLE = 3'd0, HEAD = 3'd1, BODY = 3'd2, PAD = 3'd3, TAIL = 3'd4, SUM = 3'd5;
    reg [2:0]  state = IDLE;
    reg [7:0]  at = 8'd0;               // the place in the block of the word due
    reg [63:0] next_index = 64'd0;      // the index of the next sample to come
    reg [63:0] first = 64'd0;           // the block's first sample's
    reg [31:0] number = 32'd0;
    reg        dropped = 1'b0;          // samples were dropped since the last block began
    reg [7:0]  flags = 8'd0;            // of the block in work
    reg        owed_last = 1'b0;        // the capture's last block is yet to go
    reg [7:0]  used = 8'd0;             // words of samples in the block in work
    reg [31:0] crc = 32'hFFFF_FFFF;

    function [31:0] crc32_word(input [31:0] before, input [31:0] word);
        integer bit;
        reg [31:0] value;
        begin
            value = before ^ word;  // the bytes go in lowest first, as do their bits
            for (bit = 0; bit < 32; bit = bit + 1)
                value = value[0] ? (value >> 1) ^ 32'hEDB8_8320 : value >> 1;
            crc32_word = value;
        end
    endfunction

    wire is_mark = in_valid && in_data[32];
    wire is_word = in_valid && !in_data[32];
    wire [15:0] samples = {8'd0, used} << k_log2;

    always @* begin
        case (state)
            HEAD: case (at[1:0])
                2'd0: out_word = {16'h4C50, 8'd1, flags};
                2'd1: out_word = number;
                2'd2: out_word = first[31:0];
                default: out_word = first[63:32];
            endcase
            BODY: out_word = in_data[31:0];
            TAIL: out_word = {samples, 8'd0, used};
            SUM: out_word = ~crc;
            default: out_word = 32'd0;
        endcase
    end

    assign out_valid = !rst && (state == HEAD || state == PAD || state == TAIL || state == SUM
                                || state == BODY && is_word);
    assign out_end = state == SUM;
    wire   go = out_valid && out_ready;
    // A word of samples is taken as it goes out; a mark between blocks; everything in a reset.
    assign in_take = rst ? in_valid : (state == BODY && is_word && out_ready)
                                      || (state == IDLE && is_mark);

    always @(posedge clk) begin
        lost <= 1'b0;
        if (rst) begin
            state <= IDLE;
            at <= 8'd0;
            next_index <= 64'd0;
            number <= 32'd0;
            dropped <= 1'b0;
            owed_last <= 1'b0;
            used <= 8'd0;
        end else begin
            if (finish) owed_last <= 1'b1;
            if (go) begin
                crc <= crc32_word(crc, out_word);
                at <= at + 8'd1;
            end
            case (state)
                IDLE: begin
                    at <= 8'd0;
                    used <= 8'd0;
                    crc <= 32'hFFFF_FFFF;
                    if (is_mark) begin
                        next_index <= next_index + ({32'd0, in_data[31:0]} << k_log2);
                        dropped <= 1'b1;
                        lost <= 1'b1;
                    end else if (is_word || owed_last || finish) begin
                        // a block with samples, or with none as the capture's last
                        state <= HEAD;
                        first <= next_index;
                        flags <= {3'b000, dropped, !is_word, 1'b0, width_code};
                        dropped <= 1'b0;
                        if (!is_word) owed_last <= 1'b0;
                    end
                end
                HEAD: if (go && at[1:0] == 2'd3) state <= flags[3] ? PAD : BODY;
                BODY: begin
                    if (go) begin
                        used <= used + 8'd1;
                        next_index <= next_index + (64'd1 << k_log2);
                        if (at == LAST_SAMPLE_WORD) state <= TAIL;
                    end else if (is_mark || !in_valid && (owed_last || finish)) begin
                        state <= PAD;
                    end
                end
                PAD: if (go && at == LAST_SAMPLE_WORD) state <= TAIL;
                TAIL: if (go) state <= SUM;
                SUM: if (go) begin
                    state <= IDLE;
                    number <= number + 32'd1;
                end
                default: state <= IDLE;
            endcase
        end
    end

endmodule

`default_nettype wire
