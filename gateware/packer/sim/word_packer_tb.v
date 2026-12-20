// SPDX-License-Identifier: Apache-2.0
//
// Drives rtl/word_packer.v with words of one width and writes what went in and what came out, for
// the protocol crate's reference to check (sim/check.sh, `packer_check`): every word with the
// clock it came in (`+words=<file>`, "clock word" in hexadecimal a line) and every block's words
// (`+blocks=<file>`, a word a line).
//
// The words follow SIGNAL: 0 stretches that stand still, change every few samples or at every
// sample, in turn, with words that change exactly twice and three times; 1 every sample changes
// (the worst case); 2 nothing changes (a run longer than a token holds, the flush by time); 3 one
// change every PERIOD samples. VALID: 0 a word every clock (500 MB/s), 1 a word in some clocks
// only. ROOM: 0 the FIFO always has room; 1 it has none for long stretches, so that words are
// dropped (the check then decodes every block against the words instead of comparing blocks).

`timescale 1ns / 1ps
`default_nettype none

module word_packer_tb;
    parameter WIDTH = 0;            // the blocks' code: 0 for 8 lanes, 1 for 16, 2 for 32, 3 for 4
    parameter SIGNAL = 0;
    parameter VALID = 0;
    parameter ROOM = 0;
    parameter PERIOD = 37;
    parameter WORDS = 200000;
    parameter FLUSH_BITS = 12;

    localparam BITS = WIDTH == 3 ? 4 : WIDTH == 0 ? 8 : WIDTH == 1 ? 16 : 32;
    localparam K = 32 / BITS;

    reg clk = 1'b0;
    always #4 clk = !clk;

    reg         active = 1'b0;
    reg         in_valid = 1'b0;
    reg  [31:0] in_word = 32'd0;
    wire        out_valid;
    wire [31:0] out_word;
    reg         out_room = 1'b1;
    wire        done;
    wire [31:0] lost;

    word_packer #(.FLUSH_BITS(FLUSH_BITS)) packer (
        .clk(clk), .active(active), .width(WIDTH[1:0]), .in_valid(in_valid), .in_word(in_word),
        .out_valid(out_valid), .out_word(out_word), .out_room(out_room), .done(done), .lost(lost));

    integer words_file, blocks_file;
    reg [1023:0] words_name, blocks_name;
    reg [63:0] clock = 64'd0;
    integer out_words = 0;
    always @(posedge clk) begin
        clock <= clock + 64'd1;
        if (in_valid && active) $fwrite(words_file, "%h %h\n", clock, in_word);
        if (out_valid) begin
            $fwrite(blocks_file, "%h\n", out_word);
            out_words = out_words + 1;
        end
    end

    // the FIFO's room: with ROOM, none for stretches of up to 3,000 clocks
    integer room_left = 0;
    always @(posedge clk) begin
        if (ROOM != 0) begin
            if (room_left == 0) begin
                out_room <= !out_room;
                room_left = out_room ? ($random & 2047) + 500 : ($random & 4095) + 10;
            end else begin
                room_left = room_left - 1;
            end
        end
    end

    // ---- the samples ----
    reg [31:0] value = 32'd0;           // the sample standing
    integer    every = 1;               // a change every this many samples (0: none)
    integer    left = 0;                // samples of this stretch
    integer    since = 0;               // samples since the last change
    integer    stretch_kind = 0;
    reg [63:0] index = 64'd0;
    reg [31:0] mask;

    function [31:0] next_sample(input integer unused);
        begin
            if (SIGNAL == 1) begin
                value = value + 32'h9E37_79B9;
            end else if (SIGNAL == 3) begin
                value = index / PERIOD;
            end else if (SIGNAL == 0 && every != 0) begin
                since = since + 1;
                if (since >= every) begin
                    since = 0;
                    value = value + 1 + ($random & 3);
                end
            end
            index = index + 1;
            next_sample = value & mask;
        end
    endfunction

    function [31:0] next_word(input integer unused);
        integer s;
        reg [31:0] w;
        reg [31:0] smp;
        begin
            if (SIGNAL == 0) begin
                if (left <= 0) begin
                    stretch_kind = $random & 7;
                    left = ($random & 16383) + 1;
                    case (stretch_kind)
                        0, 1: every = 0;
                        2: every = 1;
                        3: every = 2;
                        4: every = 3;
                        5: every = K;
                        6: every = 7;
                        default: every = 40;
                    endcase
                    // a long still stretch, past the longest token of 16 lanes
                    if (stretch_kind == 0 && ($random & 7) == 0) left = 140000;
                end
                left = left - K;
            end
            w = 32'd0;
            for (s = 0; s < K; s = s + 1) begin
                smp = next_sample(0);
                w = w | (smp << (BITS * s));
            end
            next_word = w;
        end
    endfunction

    integer n, gap;
    initial begin
        mask = BITS == 32 ? 32'hFFFF_FFFF : (32'd1 << BITS) - 1;
        if (!$value$plusargs("words=%s", words_name)) words_name = "words.hex";
        if (!$value$plusargs("blocks=%s", blocks_name)) blocks_name = "blocks.hex";
        words_file = $fopen(words_name, "w");
        blocks_file = $fopen(blocks_name, "w");
        repeat (5) @(posedge clk);
        active <= 1'b1;
        repeat (3) @(posedge clk);
        for (n = 0; n < WORDS; n = n + 1) begin
            in_word <= next_word(0);
            in_valid <= 1'b1;
            @(posedge clk);
            if (VALID != 0) begin
                gap = $random & 3;
                if (gap != 0) begin
                    in_valid <= 1'b0;
                    repeat (gap) @(posedge clk);
                end
            end
        end
        in_valid <= 1'b0;
        @(posedge clk);
        active <= 1'b0;
        wait (done == 1'b1);
        repeat (4) @(posedge clk);
        $fclose(words_file);
        $fclose(blocks_file);
        if (out_words % 256 != 0) begin
            $display("FAIL: %0d words out, not whole blocks", out_words);
        end else begin
            $display("PASS: %0d words in, %0d blocks out, %0d words dropped", WORDS, out_words / 256, lost);
        end
        $finish;
    end

    initial begin
        #400_000_000;
        $display("FAIL: the packer did not finish");
        $finish;
    end

endmodule

`default_nettype wire
