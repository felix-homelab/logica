// SPDX-License-Identifier: Apache-2.0
//
// Drives rtl/word_packer.v with words of one width and checks every block it sends: decoded, each
// sample against the word that went in, and bit for bit against sim/word_encoder_model.v, which is
// told of every word the packer dropped. It also writes what went in and what came out, for the
// protocol crate's reference (sim/check_words.sh, `packer_check`): every word with the clock it came
// in (`+words=<file>`, "clock word" in hexadecimal a line, and a 1 after them for a word with a cut)
// and every block's words (`+blocks=<file>`, a word a line).
//
// The words follow SIGNAL: 0 stretches that stand still, change every few samples or at every
// sample, in turn, with words that change exactly twice and three times; 1 every sample changes
// (the worst case); 2 nothing changes (a run longer than a token holds, the flush by time); 3 one
// change every PERIOD samples. SHIFT: the capture begins that many samples into the signal, so
// that a change (and with it a cut) falls on another place of a word. VALID: 0 a word every clock
// (500 MB/s), 1 a word in some clocks only, 2 a word in 300 clocks, so that a block is written
// before the next word comes. ROOM: 0 the FIFO always has room; 1 it has none for long stretches,
// so that words are dropped.
//
// CUTS, the words that come with `in_cut`: 0 none; 1 the first word, then after 1 word, 2, 3 ...
// to 270 and again from 1, with the clocks a block takes to go out left before the cut in one
// round and after it in the next, so that nothing is dropped; 2 about one word in 40, also in
// consecutive clocks, with nothing left, so that some are dropped; 3 every word; 4 the first word
// only; 5 a cut after 4,095, 4,096 and 4,097 words, in turn, at the flush of 2^12 clocks; 6 the
// word after the first 250 only, as a trigger's window hands them over.

`timescale 1ns / 1ps
`default_nettype none

module word_packer_tb;
    parameter WIDTH = 0;            // the blocks' code: 0 for 8 lanes, 1 for 16, 2 for 32, 3 for 4
    parameter SIGNAL = 0;
    parameter VALID = 0;
    parameter ROOM = 0;
    parameter CUTS = 0;
    parameter SHIFT = 0;
    parameter PERIOD = 37;
    parameter WORDS = 200000;
    parameter FLUSH_BITS = 12;

    localparam BITS = WIDTH == 3 ? 4 : WIDTH == 0 ? 8 : WIDTH == 1 ? 16 : 32;
    localparam K = 32 / BITS;
    reg [31:0] mask;                    // a sample's bits

    reg clk = 1'b0;
    always #4 clk = !clk;

    reg         active = 1'b0;
    reg         in_valid = 1'b0;
    reg  [31:0] in_word = 32'd0;
    reg         in_cut = 1'b0;
    wire        out_valid;
    wire [31:0] out_word;
    reg         out_room = 1'b1;
    wire        done;
    wire [31:0] lost;

    word_packer #(.FLUSH_BITS(FLUSH_BITS)) packer (
        .clk(clk), .active(active), .width(WIDTH[1:0]), .in_valid(in_valid), .in_word(in_word),
        .in_cut(in_cut), .out_valid(out_valid), .out_word(out_word), .out_room(out_room), .done(done), .lost(lost));

    integer words_file, blocks_file;
    reg [1023:0] words_name, blocks_name;
    reg [63:0] clock = 64'd0;
    integer out_words = 0;              // that came out and were checked
    always @(posedge clk) begin
        clock <= clock + 64'd1;
        if (in_valid && active) begin
            if (in_cut) $fwrite(words_file, "%h %h 1\n", clock, in_word);
            else $fwrite(words_file, "%h %h\n", clock, in_word);
        end
        if (out_valid) $fwrite(blocks_file, "%h\n", out_word);
    end

    // ---- the model, told of each word once the packer has taken or dropped it: `lost` says so
    // three clocks after the word came ----
    word_encoder_model #(.WIDTH(WIDTH), .FLUSH_BITS(FLUSH_BITS)) model ();
    reg         failed = 1'b0;
    reg  [2:0]  late_valid = 3'b000, late_cut = 3'b000;
    reg  [31:0] late_word [0:2];
    reg  [31:0] lost_was = 32'd0;
    reg  [32:0] history [0:WORDS-1];    // {cut, word}: what went in, by its place in the capture
    integer     taken = 0;
    integer     ended = 0;
    integer     cuts_dropped = 0;
    task fail(input [8*48-1:0] why, input integer at);
        if (!failed) begin
            failed = 1'b1;
            $display("FAIL: %0s (block %0d, word %0d)", why, out_words / 256, at);
            $finish;
        end
    endtask
    always @(posedge clk) begin
        late_valid <= {late_valid[1:0], in_valid && active};
        late_cut <= {late_cut[1:0], in_cut};
        late_word[0] <= in_word;
        late_word[1] <= late_word[0];
        late_word[2] <= late_word[1];
        lost_was <= lost;
        if (late_valid[2]) begin
            history[taken] = {late_cut[2], late_word[2]};
            taken = taken + 1;
            if (lost != lost_was) begin
                model.drop;
                if (late_cut[2]) cuts_dropped = cuts_dropped + 1;
                if (model.sent - out_words / 256 < 2) fail("a word dropped with a slot free", taken - 1);
            end else begin
                model.push(late_word[2], late_cut[2], clock);
            end
        end else if (lost != lost_was) fail("a drop without a word", taken);
        if (active) ended = 0;
        else if (ended < 9) begin
            ended = ended + 1;
            if (ended == 9 && taken != 0) model.send(1'b1);
        end
    end

    // ---- every word that comes out, against the model; every block, decoded ----
    reg  [31:0] block [0:255];
    reg  [63:0] expected = 64'd0;       // the index after the block before
    integer     triggers = 0;           // blocks with flag bit 5
    integer     place, token_at, count_left, block_samples;
    reg  [63:0] from;
    task sample_is(input [31:0] value);
        reg [32:0] word;
        begin
            word = history[expected / K];
            if (((word[31:0] >> (BITS * (expected % K))) & mask) != value) fail("a sample is not what went in", taken);
            if (word[32] && expected % K == 0 && expected != from) fail("a cut that did not begin a block", taken);
            expected = expected + 64'd1;
        end
    endtask
    always @(posedge clk) if (out_valid) begin
        place = out_words % 256;
        block[place] = out_word;
        if (out_words / 256 >= model.sent) fail("a block before its time", place);
        else if (out_word != model.ring[out_words % (64 * 256)]) fail("a word is not the model's", place);
        if (place == 255) begin
            from = {block[3], block[2]};
            if (block[0][4] ? from <= expected : from != expected) fail("a gap that is not said, or none", 2);
            expected = from;
            if (block[0][5] != (from / K < taken && history[from / K][32])) fail("flag bit 5 is wrong", 0);
            if (block[0][5]) triggers = triggers + 1;
            if (block[0][2]) begin
                token_at = 4;
                while (token_at < 4 + block[254][15:0]) begin
                    // a count of 2^32 cannot be: no run of this length is fed in
                    count_left = BITS == 32 ? block[token_at + 1] + 1 : (block[token_at] >> (BITS % 32)) + 1;
                    while (count_left > 0 && !failed) begin
                        sample_is(block[token_at] & mask);
                        count_left = count_left - 1;
                    end
                    token_at = token_at + (BITS == 32 ? 2 : 1);
                end
            end else begin
                for (block_samples = 0; block_samples < block[254][31:16]; block_samples = block_samples + 1)
                    sample_is((block[4 + block_samples / K] >> (BITS * (block_samples % K))) & mask);
            end
        end
        out_words = out_words + 1;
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
    // the words with a cut, and the clocks left for the blocks on their way
    integer stretch = 0;                // the words after which the next cut comes
    integer since_cut = 0;
    reg     leave_after = 1'b0;
    task blocks_gone;
        integer waited;
        begin
            waited = 0;
            in_valid <= 1'b0;
            repeat (6) @(posedge clk);  // the model has the word before
            while (model.sent != out_words / 256 && !failed) begin
                @(posedge clk);
                waited = waited + 1;
                if (waited == 2000) fail("a block that does not come", model.sent);
            end
            repeat (4) @(posedge clk);
        end
    endtask
    function cut_now(input integer at);
        case (CUTS)
            1: cut_now = since_cut == stretch;
            2: cut_now = $random % 40 == 0 || in_cut && $random % 4 == 0;
            3: cut_now = 1'b1;
            4: cut_now = at == 0;
            5: cut_now = since_cut == 4095 + stretch % 3;
            6: cut_now = at == 250;
            default: cut_now = 1'b0;
        endcase
    endfunction

    initial begin
        mask = BITS == 32 ? 32'hFFFF_FFFF : (32'd1 << BITS) - 1;
        if (!$value$plusargs("words=%s", words_name)) words_name = "words.hex";
        if (!$value$plusargs("blocks=%s", blocks_name)) blocks_name = "blocks.hex";
        words_file = $fopen(words_name, "w");
        blocks_file = $fopen(blocks_name, "w");
        repeat (5) @(posedge clk);
        active <= 1'b1;
        repeat (3) @(posedge clk);
        for (n = 0; n < SHIFT; n = n + 1) gap = next_sample(0);
        for (n = 0; n < WORDS; n = n + 1) begin
            gap = cut_now(n);
            // (past 250 words a full block may have gone a few words ago, so then before it too)
            if (CUTS == 1 && gap != 0 && (!leave_after || stretch > 250) && n != 0) blocks_gone;
            in_word <= next_word(0);
            in_cut <= gap != 0;
            in_valid <= 1'b1;
            @(posedge clk);
            since_cut = since_cut + 1;
            if (gap != 0) begin
                since_cut = 1;
                stretch = stretch + 1;
                if (CUTS == 1 && (leave_after || stretch == 271)) blocks_gone;
                if (CUTS == 1 && stretch == 271) begin
                    stretch = 1;
                    leave_after = !leave_after;
                end
            end
            if (VALID == 2) begin
                in_valid <= 1'b0;
                repeat (300) @(posedge clk);
            end
            if (VALID == 1) begin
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
        if (out_words % 256 != 0) fail("not whole blocks", out_words % 256);
        if (out_words / 256 != model.sent) fail("not as many blocks as the model's", model.sent);
        if (!block[0][3]) fail("the last block does not say so", 0);
        if (taken != WORDS || expected != WORDS * K) fail("samples are missing at the end", taken);
        if (triggers != model.cuts) fail("a cut without its block", triggers);
        if (CUTS == 1 && FLUSH_BITS >= 12 && WORDS >= 80000 && ~model.cut_after[249:1] != 0)
            fail("a place of a block had no cut", 0);
        if ((CUTS == 4 || CUTS == 6) && model.cuts != 1) fail("the one cut was dropped", cuts_dropped);
        if (CUTS == 1 && FLUSH_BITS >= 12 && lost != 0) fail("a word dropped with the time left for it", lost);
        if (!failed) begin
            $display("PASS: %0d words in, %0d blocks out, %0d words dropped", WORDS, out_words / 256, lost);
            if (CUTS != 0)
                $display("cuts: %0d, each the first of a block; %0d with nothing in work, %0d after 250 words of runs, %0d with a flush due, %0d on three changes or more; %0d more dropped",
                    model.cuts, model.cuts_empty, model.cuts_full, model.cuts_late, model.cuts_busy, cuts_dropped);
        end
        $finish;
    end

    initial begin
        #40_000_000;
        $display("FAIL: the packer did not finish");
        $finish;
    end

endmodule

`default_nettype wire
