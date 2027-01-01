// SPDX-License-Identifier: Apache-2.0
//
// No match of the condition is shown before the trigger's mark (issue #491), also on a busy signal
// that fires right after arming. The modes, the trigger and its gate (rtl/fast_modes.v,
// rtl/fast_trigger.v, rtl/trigger_gate.v), wired as in rtl/fast_design.v, in every mode at its top
// rate and half of it. The trigger is on input 31, which this testbench drives as a function of the
// kept sample's number; the other inputs are random.
//
// What is shown is worked out as the driver does it: the trigger's sample is `spw` times the words
// that went out before the cut (250 words if there were all of them), and the driver keeps from 32
// samples before the end of 250 words on. The mark is the place of the trigger's sample from there.
// Between the first shown sample and the mark the condition must not match once; the words before
// the cut must be the capture's; and, for one level with a count of 1, the trigger must fire on the first match from the first
// sample it looks at, not before it. It prints a line for each case and ends with "PASS", or with
// "FAIL" and how many cases showed a match before the mark.

`timescale 1ns / 1ps
`default_nettype none

module early_tb;
    localparam MOST = 16384;            // words of a capture

    reg clk = 1'b0;
    always #4 clk = !clk;

    reg          active = 1'b0;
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

    wire [2:0]   sample_bits = mode == 3'd0 ? 3'd3 : mode == 3'd1 ? 3'd4 : mode == 3'd2 ? 3'd5
                             : mode == 3'd3 ? 3'd2 : mode == 3'd4 ? 3'd1 : 3'd0;
    integer      spw;                   // kept samples in a word

    // the table: 1 level or 16 (`levels`), input 31's code in it (`code`), each counting `count`
    reg  [4:0]   levels = 5'd1;
    reg  [3:0]   code = 4'd3;           // 1 high, 3 rising, 5 either edge
    reg  [7:0]   count = 8'd1;
    wire [6:0]   table_at;
    reg  [31:0]  table_word = 32'd0;
    always @(posedge clk)
        table_word <= table_at == 7'd0 ? {20'd0, levels[3:0], 7'd0, 1'b1}
                    : table_at < 7'd5 ? {24'h010101, count}
                    : table_at[1:0] == 2'd0 ? {code, 28'h222_2222} : 32'h2222_2222;

    wire         fired;
    wire [15:0]  fired_at;
`ifdef BEFORE_FIX
    // the design up to firmware 0.1.0: looking from 250 words on
    fast_trigger trigger (
        .clk(clk), .active(active), .from(13'd8000 >> sample_bits), .count(kept),
        .samples(kept_samples), .table_at(table_at), .table_word(table_word),
        .fired(fired), .fired_at(fired_at), .level());
`else
    wire [12:0]  look_from;
    fast_trigger trigger (
        .clk(clk), .active(active), .from(look_from), .count(kept),
        .samples(kept_samples), .table_at(table_at), .table_word(table_word),
        .fired(fired), .fired_at(fired_at), .level());
`endif

    wire         out_active, out_valid, out_cut;
    wire [31:0]  out_word;
    trigger_gate gate (
        .clk(clk), .active(active), .gated(1'b1), .sample_bits(sample_bits),
        .word_valid(word_valid), .word(word), .fired(fired), .fired_at(fired_at),
`ifndef BEFORE_FIX
        .look_from(look_from),
`endif
        .out_active(out_active), .out_valid(out_valid), .out_word(out_word), .out_cut(out_cut));

    // ---- input 31 as a function of the kept sample's number ----
    localparam BUSY = 0, HIGH = 1, STEP = 2, CHANGING = 3;
    integer signal = BUSY, step_at = 0;
    function level31(input integer n);
        case (signal)
            BUSY: level31 = n % 10 >= 5;        // a rise at every sample that ends in 5
            HIGH: level31 = 1'b1;               // true at arming
            STEP: level31 = n >= step_at;       // one rise
            default: level31 = n % 2 != 0;      // an edge at every sample
        endcase
    endfunction
    // whether the condition matches at a sample
    function matches(input integer n);
        case (code)
            4'd1: matches = level31(n);
            4'd3: matches = n > 0 && level31(n) && !level31(n - 1);
            default: matches = n > 0 && level31(n) != level31(n - 1);
        endcase
    endfunction

    reg [31:0] raw [0:MOST - 1];
    reg [31:0] sent [0:299];            // the words before the cut and a little after
    integer seed = 1, clocks, came, given, cut_at, spacing, first_time;

    always @(negedge clk) begin
        if (out_valid) begin
            if (given < 300) sent[given] = out_word;
            if (out_cut) cut_at = given;
            given = given + 1;
        end
        if (word_valid && active) begin
            raw[came] = word;
            came = came + 1;
        end
    end

    integer t, n;
    task give;
        begin
            for (t = 0; t < 8; t = t + 1) times[32*t +: 32] = $random(seed);
            for (t = 0; t < 8; t = t + 1) begin
                n = 8 * clocks + t < first_time ? 0 : (8 * clocks + t - first_time) / spacing;
                times[8*31 + t] = level31(n);
            end
            clocks = clocks + 1;
            @(posedge clk);
            #1;
        end
    endtask

    integer shown = 0, wrong = 0, cases = 0, bad_words = 0, misplaced = 0, lost = 0;
    reg [63:0] pair;

    task run(input [8*28-1:0] name);
        integer fire, index, base, mark, k, r, found, first, look;
        begin
            repeat (8) @(posedge clk);
            #1;
            given = 0;
            came = 0;
            clocks = 0;
            cut_at = -1;
            active = 1'b1;
            while (given < 280 && clocks < 60000) give;
            cases = cases + 1;
            if (cut_at < 0) begin
                lost = lost + 1;
                $display("%0s, mode %0d, divide %0d: no trigger", name, mode, divide);
                active = 1'b0;
                disable run;
            end
            fire = fired_at;
            index = spw * cut_at;
            base = 250 * spw - 32;
            mark = index - base;
            r = fire % spw;
            // the shown samples before the mark, by their numbers in the capture
            // (with a count or levels the condition matches before by intent: not judged)
            found = 0;
            if (count == 8'd1 && levels == 5'd1)
                for (k = fire - mark; k < fire; k = k + 1) if (matches(k)) found = found + 1;
            // the words before the trigger's, and its own
            for (k = 0; k <= cut_at; k = k + 1) begin
                first = fire / spw - cut_at + k;
                pair = {raw[first + 1], raw[first]} >> (r << sample_bits);
                if (sent[k] !== pair[31:0]) bad_words = bad_words + 1;
            end
            // the first match from where the new design looks, counted as the level says
            look = 250 * spw - 32;
            k = look;
            begin : search
                integer left, level;
                left = count;
                level = 0;
                forever begin
                    if (matches(k) && (code != 4'd1 || k == look || !matches(k - 1))) begin
                        left = left - 1;
                        if (left == 0) begin
                            level = level + 1;
                            if (level == (levels[3:0] == 4'd0 ? 16 : levels)) disable search;
                            left = count;
                        end
                    end
                    k = k + 1;
                end
            end
            if (fire != k) misplaced = misplaced + 1;
            if (found != 0 || mark < 0) wrong = wrong + 1;
            shown = shown + found;
            $display("%0s, mode %0d, divide %0d: fired on sample %0d (%0d is the first from %0d), %0d words before it, mark at %0d, %0d matches shown before the mark",
                     name, mode, divide, fire, k, look, cut_at, mark, found);
            active = 1'b0;
        end
    endtask

    integer m, d;
    initial begin
        repeat (4) @(posedge clk);
        for (m = 0; m < 6; m = m + 1) for (d = 0; d < (m < 4 ? 2 : 1); d = d + 1) begin
            #1 mode = m;
            #1 spw = 32 >> sample_bits;
            spacing = m >= 4 ? 1 : d == 0 ? 8 / spw : 16 / spw;
            divide = spacing;
            first_time = m >= 4 ? 0 : 8;

            signal = BUSY; code = 4'd3; levels = 5'd1; count = 8'd1;
            run("busy, rising");
            count = 8'd255;
            run("busy, rising, count 255");
            count = 8'd1; signal = CHANGING; code = 4'd5; levels = 5'd16;
            run("16 levels of edges");
            signal = HIGH; code = 4'd1; levels = 5'd1;
            run("high at arming");
            // one rise, at the first sample looked at, beside it and where 250 words are
            signal = STEP; code = 4'd3;
            step_at = 250 * spw - 32; run("one rise, first looked at");
            step_at = 250 * spw - 1;  run("one rise, before 250 words");
            step_at = 250 * spw;      run("one rise, at 250 words");
            step_at = 250 * spw + 40; run("one rise, later");
        end
        if (wrong != 0 || bad_words != 0 || misplaced != 0 || lost != 0)
            $display("FAIL: %0d of %0d cases show a match before the mark (%0d matches), %0d wrong words, %0d not on the first match, %0d without a trigger",
                     wrong, cases, shown, bad_words, misplaced, lost);
        else
            $display("PASS: %0d cases, no match shown before a mark, every word right", cases);
        $finish;
    end
endmodule

`default_nettype wire
