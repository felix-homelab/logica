// SPDX-License-Identifier: Apache-2.0
//
// Runs the trigger (rtl/fast_trigger.v) behind the divider (rtl/fast_divide.v) at one DIVIDE over
// the cases of the protocol crate's `trigger_vectors` (+vectors=<file>), and compares the sample it
// fires on with the reference's. The table is read as from rtl/fast_settings.v, a clock after its
// place. The sample times the divide does not keep hold the opposite of every input, so a trigger
// that looked at one would not agree. Before each case the capture is stopped somewhere in its
// first clocks and begun again, so a stop has to leave nothing behind.
//
// +fired=<file> gets the sample of each case for `trigger_check`, a line each. It asserts that
// the buffer never holds more than MOST entries (rtl/fast_trigger.v says why) and that the
// trigger says it fired at most LATE clocks after its sample came out of the divider, and at
// divide 1 that it did get that full. Cases of its own: 16 levels completed on 16 samples in a row
// while the capture goes on, from each place of a clock; an edge on one input that counts samples in
// a row; a capture that begins with another value than the one before ended with; and at divides 1
// and 2 a wait of 70,003 samples, past the 16 bits of `fired_at`. One line of PASS or FAIL.

`timescale 1ns / 1ps
`default_nettype none

module trigger_tb;
    parameter DIVIDE = 1;
    localparam MOST = 150;
    localparam LATE = 160;
    localparam LONG = 70003;

    reg clk = 1'b0;
    always #4 clk = !clk;

    reg          active = 1'b0;
    reg  [12:0]  from = 13'd0;
    reg  [255:0] times = 256'd0;
    wire [3:0]   count;
    wire [255:0] samples;
    fast_divide divider (
        .clk(clk), .active(active), .divide(DIVIDE[23:0]), .period(24'd0), .times(times),
        .count(count), .samples(samples));

    reg  [31:0] words [0:127];          // the table's frame
    wire [6:0]  table_at;
    reg  [31:0] table_word = 32'd0;
    always @(posedge clk) table_word <= words[table_at];

    wire        fired;
    wire [15:0] fired_at;
    wire [4:0]  level;
    fast_trigger dut (
        .clk(clk), .active(active), .from(from), .count(count), .samples(samples),
        .table_at(table_at), .table_word(table_word), .fired(fired), .fired_at(fired_at),
        .level(level));

    // the entries the buffer has to keep: from the one the compare has got to
    reg  [8:0]  filled;
    integer     most = 0;
    always @(negedge clk) begin
        filled = dut.write_at - dut.sum_at;
        if (active && dut.sum_here && filled > most) most = filled;
    end

    reg [35:0]  lines [0:1048575];
    reg [8191:0] name;
    integer     log = 0;
    integer     at = 0;                 // the line
    integer     cases = 0, fires = 0, levels_most = 0, latest = 0, long_level = 0;
    integer     word_count, first_sample, length;
    integer     clocks, t, sample, stop, late, seed;
    reg  [31:0] expected;

    // the sample n of the case: from the lines, or made here: 1 every input turns with every
    // sample, 2 input 31 rises at sample LONG
    integer     made = 0;
    function [31:0] value(input integer n);
        value = made == 1 ? {32{n[0]}} : made == 2 ? (n >= LONG ? 32'h8000_0000 : 32'd0)
              : lines[first_sample + n][31:0];
    endfunction

    // one clock of the capture; `clocks` from its begin
    task give;
        begin
            for (t = 0; t < 8; t = t + 1) begin : each
                reg [31:0] now;
                integer    i;
                sample = (8 * clocks + t) / DIVIDE;
                now = value(sample < length ? sample : length - 1);
                if (sample < length && (8 * clocks + t) % DIVIDE != 0) now = ~now;
                for (i = 0; i < 32; i = i + 1) times[8*i + t] = now[i];
            end
            clocks = clocks + 1;
            @(negedge clk);
        end
    endtask

    task capture;
        begin
            clocks = 0;
            active = 1'b1;
            late = 0;
            while (!fired && 8 * clocks < length * DIVIDE) begin
                if (expected != 32'hffff_ffff && 8 * clocks > expected * DIVIDE) late = late + 1;
                give;
            end
        end
    endtask

    task fail(input [8*40-1:0] what);
        begin
            $display("FAIL: case %0d at divide %0d: %0s, sample %0d, expected %0d, level %0d", cases, DIVIDE, what,
                     fired ? $signed({16'd0, fired_at}) : -1, $signed(expected), level);
            $finish;
            #1;
        end
    endtask

    // The clock with the case's last sample may bring a few more, which hold it: what fires on one
    // of those is not the case's.
    reg         found;
    task one_case;
        begin
            // begun and stopped somewhere, then again
            stop = $random(seed);
            stop = stop[5:0];
            clocks = 0;
            active = 1'b1;
            while (clocks < stop && 8 * clocks < length * DIVIDE) give;
            active = 1'b0;
            @(negedge clk);
            if (stop[0]) @(negedge clk);
            if (fired || level != 5'd0) fail("a stop left the trigger as it was");

            capture;
            // the pipeline runs out with the divider standing still
            if (!fired) begin
                @(posedge clk);
                #1 force divider.count = 4'd0;
                repeat (LATE) if (!fired) begin
                    if (expected != 32'hffff_ffff) late = late + 1;
                    @(negedge clk);
                end
                release divider.count;
            end
            found = fired && (made != 0 || fired_at < length);
            if (found != (expected != 32'hffff_ffff)) fail(found ? "it fired" : "it did not fire");
            if (found && fired_at != expected[15:0]) fail("it fired on another");
            if (found && late > latest) latest = late;
            if (late > LATE) fail("it fired late");
            if (found) begin
                fires = fires + 1;
                if (level != words[0][12:8]) fail("the levels completed are not the table's");
                if (level > levels_most) levels_most = level;
                repeat (3) give;
                if (!fired || fired_at != expected[15:0]) fail("it did not hold");
            end
            active = 1'b0;
            @(negedge clk);
        end
    endtask

    initial begin
        seed = DIVIDE;
        if (!$value$plusargs("vectors=%s", name)) begin
            $display("FAIL: no +vectors");
            $finish;
        end
        $readmemh(name, lines);
        if ($value$plusargs("fired=%s", name)) log = $fopen(name, "w");
        repeat (4) @(negedge clk);
        while (lines[at][35:32] == 4'h1) begin
            word_count = 0;
            while (lines[at][35:32] == 4'h1) begin
                words[word_count] = lines[at][31:0];
                word_count = word_count + 1;
                at = at + 1;
            end
            from = lines[at][12:0];
            first_sample = at + 1;
            at = at + 1;
            while (lines[at][35:32] == 4'h3) at = at + 1;
            length = at - first_sample;
            expected = lines[at][31:0];
            at = at + 1;
            @(negedge clk);
            one_case;
            if (log != 0) $fdisplay(log, "%08x", found ? {16'd0, fired_at} : 32'hffff_ffff);
            cases = cases + 1;
        end
        if (lines[at][35:32] !== 4'hf || cases == 0) begin
            $display("FAIL: the vectors end at line %0d without their last line", at);
            $finish;
            #1;
        end
        // 16 levels of any edge, on 16 samples in a row, in a capture that goes on meanwhile, from
        // each place of a clock
        made = 1;
        length = 4000;
        words[0] = 32'h0001_1001;
        for (at = 1; at < 5; at = at + 1) words[at] = 32'h0101_0101;
        for (at = 5; at < 69; at = at + 1) words[at] = 32'h5555_5555;
        for (at = 0; at < 8; at = at + 1) begin
            from = 13'd248 + at;
            expected = from + 15;
            @(negedge clk);
            one_case;
        end
        // a level with an edge on one input only, which counts samples in a row: for each word of
        // its conditions
        words[0] = 32'h0001_0101;
        words[1] = 32'h0000_0003;
        for (at = 0; at < 4; at = at + 1) begin
            for (t = 0; t < 4; t = t + 1) words[5 + t] = t == at ? 32'h2222_2225 : 32'h2222_2222;
            from = 13'd255;
            expected = 32'd257;
            @(negedge clk);
            one_case;
        end
        // the capture's first sample has no edge, whatever the capture before ended with: input 0
        // falls at sample 2 first
        words[1] = 32'h0000_0001;
        words[5] = 32'h2222_2224;
        words[8] = 32'h2222_2222;
        from = 13'd0;
        expected = 32'd2;
        for (at = 0; at < 2; at = at + 1) begin
            @(negedge clk);
            one_case;
        end
        // the long wait
        made = 2;
        words[0] = 32'h0001_0101;
        words[1] = 32'h0000_0001;
        words[5] = 32'h2222_2222;
        words[6] = 32'h2222_2222;
        words[7] = 32'h2222_2222;
        words[8] = 32'h3222_2222;
        from = 13'd8000;
        length = LONG + 100;
        expected = LONG;
        @(negedge clk);
        if (DIVIDE <= 2) one_case;

        if (most > MOST)
            $display("FAIL: the buffer held %0d entries, more than %0d", most, MOST);
        else if (levels_most != 16)
            $display("FAIL: no case completed 16 levels");
        else if (DIVIDE == 1 && most < 120)
            $display("FAIL: the buffer held %0d entries at most: 16 levels back to back did not fill it", most);
        else
            $display("PASS: divide %0d, %0d cases of which %0d fire and those made here, the buffer held at most %0d entries, fired at most %0d clocks late",
                     DIVIDE, cases, fires - (DIVIDE <= 2 ? 15 : 14), most, latest);
        $finish;
    end
endmodule

`default_nettype wire
