// SPDX-License-Identifier: Apache-2.0
//
// Runs the trigger's gate (rtl/trigger_gate.v) between the modes with their divider and the trigger
// itself (rtl/fast_modes.v, rtl/fast_trigger.v), wired as in rtl/fast_design.v, in every mode at the
// rates below, and compares every word it hands on with the rule: the words of the capture, moved
// so that the trigger's sample is the first of the word that comes with the cut, from 250 words
// before it on, or from the capture's first word when it has fewer.
//
// The inputs change at random every nanosecond, but for input 31, which only the trigger looks at:
// it holds still until the trigger is to fire. The trigger is one level (input 31 rises) or 16 (it turns
// at 16 samples in a row, the last of them the one to fire on: the latest a trigger comes). It
// fires at every place in a word, on the first sample it may, in a later word, and after more words
// than the ring holds and than the gate tells apart (2,048).
//
// Checked besides: that the ring gives at most 15 words in 16 clocks while it has room and never
// holds more than it has; that at a word in every clock nothing is lost for as long as the capture
// runs; that a stop before the trigger leaves nothing, not in the next capture either, and one
// after it no word from the middle; and that without a trigger the words and `active` come out as
// they went in, three clocks later. It ends with "PASS" or stops at the first thing that is wrong.

`timescale 1ns / 1ps
`default_nettype none

module gate_tb;
    localparam MOST = 65536;            // words of a capture

    reg clk = 1'b0;
    always #4 clk = !clk;

    reg          active = 1'b0;
    reg          gated = 1'b0;
    reg  [2:0]   mode = 3'd0;
    reg  [23:0]  divide = 24'd4;
    reg  [255:0] times = 256'd0;
    wire [79:0]  map = {5'd15, 5'd14, 5'd13, 5'd12, 5'd11, 5'd10, 5'd9, 5'd8,
                        5'd7, 5'd6, 5'd5, 5'd4, 5'd3, 5'd2, 5'd1, 5'd0};
    wire [3:0]   kept;
    wire [255:0] kept_samples;
    wire         word_valid;
    wire [31:0]  word;
    fast_modes modes (
        .clk(clk), .active(active), .mode(mode), .divide(divide), .period(24'd0), .times(times),
        .map(map), .used(32'hFFFF_FFFF), .kept(kept), .kept_samples(kept_samples), .word_valid(word_valid), .word(word));

    // log2 of the bits of a kept sample in a word, and the samples in a word
    wire [2:0]   sample_bits = mode == 3'd0 ? 3'd3 : mode == 3'd1 ? 3'd4 : mode == 3'd2 ? 3'd5
                             : mode == 3'd3 ? 3'd2 : mode == 3'd4 ? 3'd1 : 3'd0;
    integer      in_word;
    reg          chain = 1'b0;          // 16 levels, else one
    wire [6:0]   table_at;
    reg  [31:0]  table_word = 32'd0;
    always @(posedge clk)
        table_word <= table_at == 7'd0 ? (chain ? 32'h0000_1001 : 32'h0000_0101)
                    : table_at < 7'd5 ? 32'h0101_0101
                    : table_at[1:0] == 2'd0 ? (chain ? 32'h5222_2222 : 32'h3222_2222) : 32'h2222_2222;
    wire         fired;
    wire [15:0]  fired_at;
    wire [12:0]  look_from;
    fast_trigger trigger (
        .clk(clk), .active(active && gated), .from(look_from), .count(kept),
        .samples(kept_samples), .table_at(table_at), .table_word(table_word),
        .fired(fired), .fired_at(fired_at), .level());

    wire         out_active, out_valid, out_cut;
    wire [31:0]  out_word;
    trigger_gate dut (
        .clk(clk), .active(active), .gated(gated), .sample_bits(sample_bits),
        .word_valid(word_valid), .word(word), .fired(fired), .fired_at(fired_at), .look_from(look_from),
        .out_active(out_active), .out_valid(out_valid), .out_word(out_word), .out_cut(out_cut));

    integer seed = 1;
    integer captures = 0, all_words = 0, most = 0, latest = 0;
    integer target;                     // the kept sample to fire on
    integer given, came, clocks, beats, late;
    reg [31:0] raw [0:MOST - 1];
    reg [63:0] pair;
    reg [15:0] recent;                  // the clocks a word went out in
    reg [32:0] through [0:2];           // without a trigger: what must come out
    reg [2:0]  through_active;
    integer    first_word, bits_on, ahead;

    task fail(input [8*70-1:0] why);
        begin
            $display("FAIL: %0s (mode %0d, divide %0d, the trigger's sample %0d, capture %0d, word %0d, clock %0d)",
                     why, mode, divide, target, captures, given, clocks);
            $finish;
            #1;
        end
    endtask

    always @(negedge clk) begin
        // what went out in the clock before, against what had come
        if (gated && out_valid) begin
            pair = {raw[first_word + given + 1], raw[first_word + given]} >> bits_on;
            if (first_word + given + 1 >= came) fail("a word went out before the one after it came");
            if (out_word !== pair[31:0]) fail("a word is not the capture's at its place");
            if (out_cut !== (given == ahead)) fail("the cut is not on the trigger's word");
            given = given + 1;
            all_words = all_words + 1;
        end else if (gated && out_cut) fail("a cut without a word");
        if (gated) begin
            recent = {recent[14:0], out_valid};
            if (recent == 16'hffff && dut.waiting < 11'd700) fail("more than 15 words in 16 clocks");
            if (dut.open && dut.waiting > most) most = dut.waiting;
            if (dut.open && dut.waiting > 11'd1000) fail("the ring is full");
            if (!active && given != 0 && out_valid && !out_active) fail("a word after the end");
        end else begin
            if (out_valid !== through[2][32] || out_active !== through_active[2] || out_cut)
                fail("without a trigger a word does not go straight through");
            if (out_valid && out_word !== through[2][31:0]) fail("without a trigger a word was changed");
            through[2] = through[1];
            through[1] = through[0];
            through[0] = {word_valid && active, word};
            through_active = {through_active[1:0], active};
        end
        if (word_valid && active) begin
            raw[came] = word;
            came = came + 1;
        end
    end

    // one clock's sample times: everything random, and input 31 as the trigger needs it
    integer t, n, spacing, first_time;
    task give;
        begin
            for (t = 0; t < 8; t = t + 1) times[32*t +: 32] = $random(seed);
            for (t = 0; t < 8; t = t + 1) begin
                n = 8 * clocks + t - first_time < 0 ? 0 : (8 * clocks + t - first_time) / spacing;
                times[8*31 + t] = !chain ? n >= target : n < target - 15 ? 1'b1
                                : n > target ? 1'b1 : (n - target) % 2 == 0;
            end
            clocks = clocks + 1;
            @(posedge clk);
            #1;
        end
    endtask

    // a capture: to the trigger and `after` more clocks; `stop` clocks at most
    task capture(input integer after, input integer stop);
        begin
            repeat (6) @(posedge clk);
            #1;
            given = 0;
            came = 0;
            clocks = 0;
            late = 0;
            recent = 16'd0;
            ahead = target / in_word < 250 ? target / in_word : 250;
            first_word = target / in_word - ahead;
            bits_on = (target % in_word) << sample_bits;
            active = 1'b1;
            while (clocks < stop && (gated ? given == 0 : clocks < after)) begin
                if (8 * clocks > target * spacing) late = late + 1;
                if (late > 400 + 2 * in_word * spacing / 8) fail("nothing came of the trigger");
                give;
            end
            if (gated && clocks < stop) begin
                if (late > latest) latest = late;
                for (t = after; t > 0; t = t - 1) begin : more
                    integer left;
                    left = t;
                    give;
                    t = left;
                end
                // it keeps up: all but what waits for a clock or two, or with a word in every clock
                // what the ring was let fill with
                if (came - first_word - given > (spacing * in_word <= 8 ? 800 : 8) && after >= 2500)
                    fail("words stay behind");
            end
            active = 1'b0;
            repeat (8) @(posedge clk);
            #1;
            if (gated && clocks >= stop && target > 8 * stop && given != 0) fail("a word without the trigger");
            captures = captures + 1;
        end
    endtask

    integer m, d, place;
    initial begin
        through[0] = 33'd0; through[1] = 33'd0; through[2] = 33'd0;
        through_active = 3'd0;
        given = 0; came = 0; clocks = 0; recent = 16'd0; target = 0; first_word = 0; bits_on = 0;
        repeat (4) @(posedge clk);
        for (m = 0; m < 6; m = m + 1) for (d = 0; d < (m < 4 ? 4 : 1); d = d + 1) begin
            // twice the plain top (a word in every clock), the top, a rate between two, a slow one
            #1 mode = m;
            in_word = 32 >> sample_bits;
            #1 in_word = 32 >> sample_bits;
            spacing = m >= 4 ? 1 : d == 0 ? 8 / in_word : d == 1 ? 16 / in_word : d == 2 ? 40 / in_word + 3 : 25;
            divide = spacing;
            first_time = m >= 4 ? 0 : 8;
            gated = 1'b1;
            // (at the slow rate, where a capture takes long, only the first and the last place)
            for (place = 0; place < in_word; place = place + (d == 3 && in_word > 1 ? in_word - 1 : 1)) begin
                // before 250 words, where the first block is short: from the first sample it looks at
                chain = 1'b0;
                target = 250 * in_word - 32 + place;
                capture(320, 1 << 30);
                chain = place[0];
                // on the first sample it may (16 levels: as soon as they can), and later
                target = 250 * in_word + place + (chain ? 16 / in_word * in_word + in_word : 0);
                capture(320, 1 << 30);
                target = target + in_word * ({$random(seed)} % (d == 3 ? 40 : 150));
                capture(100, 1 << 30);
                // a stop while it waits, and one in the middle of what the ring hands on
                if (place < 4) begin
                    target = 1 << 22;
                    capture(0, 40 + {$random(seed)} % 1500);
                    target = 250 * in_word + place;
                    if (chain) target = target + 32;
                    capture({$random(seed)} % 300, 1 << 30);
                end
            end
            // a stop around the word that goes with the cut: it goes with it or not at all
            if (m == 0 && d == 1) for (place = 258; place < 278; place = place + 1) begin
                chain = 1'b0;
                target = 251 * in_word + 1;
                capture(place, 1 << 30);
            end
            // a long wait, then long enough for the ring to fill at a word in every clock
            chain = 1'b0;
            target = (d == 3 ? 1100 : 2100) * in_word + in_word - 1;
            capture(m < 4 && d == 0 ? 11000 : 2500, 1 << 30);
            gated = 1'b0;
            repeat (4) @(posedge clk);
            #1 capture(700, 1 << 30);
            capture(5, 1 << 30);
            repeat (4) @(posedge clk);
            #1;
        end
        if (most < 768) fail("the ring never filled: the rate above the packer's was not run");
        $display("PASS: %0d captures, %0d words, the ring held at most %0d words, the first came at most %0d clocks after its sample",
                 captures, all_words, most, latest);
        $finish;
    end
endmodule

`default_nettype wire
