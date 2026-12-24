// SPDX-License-Identifier: Apache-2.0
//
// Runs the modes (rtl/fast_modes.v on rtl/fast_divide.v, the one divider) on their own against
// the rule written out sample by sample: sample k of a capture is at k * divide ns from its first
// sample time, lane i of it is input map[i], and the samples fill 32-bit words, the first lowest.
// Every mode, at every divide from its least to 40 ns and at 100, 250, 1,000 and 1,013 ns, twice
// each, with random inputs that change every nanosecond, a random lane map and a random length.
//
// Checked: every bit of every word; the clock a word comes at, 4 after the clock that held its
// last sample (so what the FIFO behind it drops does not depend on the mode); and that no word is
// missing when sampling stops. A capture's first sample time is time 0 of the second clock of
// `active`, for the folded modes 4 and 5 of the first (rtl/fast_modes.v).
//
// PATTERN = 1: the test pattern of sample k, the stream pattern or one that changes every sample or
// every few, in place of the inputs.
//
// It ends with "PASS" or stops at the first thing that is wrong. check_modes.sh runs it, and
// copies of the design with one fault, which it must find.

`timescale 1ns / 1ps
`default_nettype none

module modes_tb;

    parameter PATTERN = 0;
    localparam MOST = 8192;             // clocks a capture may take here

    reg          clk = 1'b0;
    always #4 clk = ~clk;

    reg          active = 1'b0;
    reg  [2:0]   mode = 3'd0;
    reg  [23:0]  divide = 24'd4;
    reg  [23:0]  period = 24'd0;
    reg  [255:0] times = 256'd0;
    reg  [79:0]  map = 80'd0;
    reg  [31:0]  used = 32'hFFFF_FFFF;  // the lanes in use
    wire         word_valid;
    wire [31:0]  word;

    fast_modes #(.PATTERN(PATTERN)) dut (
        .clk(clk), .active(active), .mode(mode), .divide(divide), .period(period),
        .times(times), .map(map), .used(used), .word_valid(word_valid), .word(word));

    integer seed = 1;
    reg [255:0] seen [0:MOST - 1];      // the sample times of each clock of `active`
    integer     at = 0;                 // this clock, from the first of `active`
    integer     lanes, spacing, first;  // the mode's lanes, ns between samples, the first's time
    integer     words = 0;              // of this capture
    integer     all_words = 0;
    integer     captures = 0;

    task fail(input [8*60-1:0] why);
        begin
            $display("FAIL: %0s (mode %0d, divide %0d, period %0d, word %0d, clock %0d)",
                     why, mode, divide, period, words, at);
            $finish;
        end
    endtask

    // what sample k's lane must be
    function wanted(input integer k, input integer lane);
        integer ns;
        reg [31:0] value;
        reg [255:0] then;
        begin
            ns = first + k * spacing;
            then = seen[ns / 8];
            if (PATTERN != 0 && mode < 4 && period != 0) value = k / period;
            else value = k % 2048 >= 1024 ? k : k - k % 1024;
            if (PATTERN != 0) wanted = value[lane];
            else wanted = then[8 * (lanes == 32 ? lane : map[5*lane +: 5]) + ns % 8];
            // a lane that is not in use is 0, the test pattern's too
            if (!used[lane]) wanted = 1'b0;
        end
    endfunction

    integer b;
    always @(negedge clk) begin
        if (word_valid) begin
            for (b = 0; b < 32; b = b + 1)
                if (word[b] !== wanted(words * (32 / lanes) + b / lanes, b % lanes))
                    fail("a word is not the samples the divide keeps");
            if (at != (first + ((words + 1) * (32 / lanes) - 1) * spacing) / 8 + 4)
                fail("a word did not come 4 clocks after its last sample");
            words = words + 1;
        end
    end

    task capture(input integer length);
        integer clocks, r, samples;
        begin
            repeat (3) @(posedge clk);
            words = 0;
            #1 at = 0;
            active = 1'b1;
            for (clocks = 0; clocks < length + 12; clocks = clocks + 1) begin
                for (r = 0; r < 8; r = r + 1) times[32*r +: 32] = $random(seed);
                seen[clocks] = times;
                active = clocks < length;
                @(posedge clk);
                #1 at = clocks + 1;
            end
            // sample times first to 8 length - 1 were there
            samples = (8 * length - first + spacing - 1) / spacing;
            if (words != samples / (32 / lanes)) fail("a capture has not all its words");
            all_words = all_words + words;
            captures = captures + 1;
        end
    endtask

    integer m, d, turn, length;
    initial begin
        repeat (4) @(posedge clk);
        for (m = 0; m < 6; m = m + 1) begin
            lanes = m == 0 ? 8 : m == 1 ? 16 : m == 2 ? 32 : m == 3 ? 4 : m == 4 ? 2 : 1;
            first = m >= 4 ? 0 : 8;
            for (d = m >= 4 ? 1 : lanes / 4; d <= 44; d = d + 1) begin
                for (turn = 0; turn < 3; turn = turn + 1) begin
                    #1 mode = m;
                    divide = d == 41 ? 100 : d == 42 ? 250 : d == 43 ? 1000 : d == 44 ? 1013 : d;
                    spacing = m >= 4 ? 1 : divide;
                    period = turn != 1 ? 0 : d % 3 == 0 ? 1 : 8 + {$random(seed)} % 40;
                    map = {$random(seed), $random(seed), $random(seed)};
                    // two captures with every lane, one with any
                    used = turn < 2 ? 32'hFFFF_FFFF : $random(seed);
                    // at least 3 words, and a stop anywhere in one
                    length = 3 * (32 / lanes) * spacing / 8 + 40 + {$random(seed)} % 200;
                    if (length + 12 > MOST) fail("the testbench has no room for this capture");
                    capture(length);
                end
            end
        end
        if (PATTERN != 0) $display("PASS: %0d captures, %0d words, the test pattern", captures, all_words);
        else $display("PASS: %0d captures, %0d words, random inputs", captures, all_words);
        $finish;
    end

endmodule

`default_nettype wire
