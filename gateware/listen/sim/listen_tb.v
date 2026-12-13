// SPDX-License-Identifier: Apache-2.0
//
// Checks listen_top in a simulator, with TICK_BITS = 4: while the lines are still the light
// flashes blue for 4 clocks in every 64 and is never green; after any one of the 41 lines
// changes, either way, it is green for 15 clocks and not blue; red is never on, never two
// colours at once, and the PWM outputs stay low. Lines that are high from the start do not
// count as a change. It ends with "PASS" or stops at the first thing that is wrong.
//
//   iverilog -g2005 -o listen_tb.vvp gateware/listen/sim/listen_tb.v gateware/listen/rtl/listen_top.v
//   vvp listen_tb.vvp

`timescale 1ns / 1ps
`default_nettype none

module listen_tb;

    localparam TICK_BITS = 4;
    localparam ROUND = 1 << (TICK_BITS + 2);
    localparam FLASH = 1 << (TICK_BITS - 2);
    localparam GREEN = (1 << TICK_BITS) - 1;

    reg clk = 1'b0;
    always #10 clk = ~clk;  // 50 MHz

    // Some lines high from the start, as pulled lines on the board would be.
    reg  [40:0] lines = 41'h1_5A5A_00FF;
    wire        led_red_n;
    wire        led_green_n;
    wire        led_blue_n;
    wire [3:0]  pwm_out;

    listen_top #(
        .TICK_BITS(TICK_BITS)
    ) dut (
        .clk_50m(clk),
        .to_mcu(lines[40:37]),
        .from_mcu(lines[36:32]),
        .mcu_data(lines[31:0]),
        .led_red_n(led_red_n),
        .led_green_n(led_green_n),
        .led_blue_n(led_blue_n),
        .pwm_out(pwm_out)
    );

    integer clocks = 0;   // rising edges so far
    integer greens = 0;   // clocks with green on since the last reset of the count
    integer blues = 0;
    integer line;
    integer cycle;

    // What must hold on every clock, whatever the lines do.
    always @(negedge clk) begin
        clocks = clocks + 1;
        if (led_red_n !== 1'b1) begin
            $display("FAIL clock %0d: red is on", clocks);
            $finish;
        end
        if (led_green_n === 1'b0 && led_blue_n === 1'b0) begin
            $display("FAIL clock %0d: green and blue at once", clocks);
            $finish;
        end
        if (pwm_out !== 4'b0000) begin
            $display("FAIL clock %0d: a PWM output is not low (%b)", clocks, pwm_out);
            $finish;
        end
        if (led_green_n === 1'b0) greens = greens + 1;
        if (led_blue_n === 1'b0) blues = blues + 1;
    end

    initial begin
        // Still lines, from the first clock: three rounds, blue 4 clocks in each, in the
        // first sixteenth of the round, and no green although some lines start high.
        for (cycle = 0; cycle < 3 * ROUND; cycle = cycle + 1) begin
            @(negedge clk);
            #1;
            // after `clocks` rising edges the counter holds `clocks`
            if ((led_blue_n === 1'b0) !== ((clocks % ROUND) < FLASH)) begin
                $display("FAIL clock %0d: blue is %s", clocks, led_blue_n ? "off" : "on");
                $finish;
            end
        end
        if (greens != 0) begin
            $display("FAIL: green was on for %0d clocks with still lines", greens);
            $finish;
        end
        if (blues != 3 * FLASH) begin
            $display("FAIL: blue was on for %0d clocks in three rounds, want %0d", blues, 3 * FLASH);
            $finish;
        end

        // Every line in turn, changed once: green for exactly GREEN clocks, no blue meanwhile.
        for (line = 0; line < 41; line = line + 1) begin
            greens = 0;
            @(posedge clk);
            #3 lines[line] = ~lines[line];
            // three clocks through the registers, then green; wait until it is over
            repeat (3 + GREEN + 4) begin
                @(negedge clk);
                #1;
                if (led_green_n === 1'b0 && led_blue_n === 1'b0) begin
                    $display("FAIL line %0d: blue during green", line);
                    $finish;
                end
            end
            if (greens != GREEN) begin
                $display("FAIL line %0d: green for %0d clocks, want %0d", line, greens, GREEN);
                $finish;
            end
            if (led_green_n !== 1'b1) begin
                $display("FAIL line %0d: green does not end", line);
                $finish;
            end
        end

        // A line that keeps changing keeps the light green, and the flash comes back after.
        greens = 0;
        repeat (2 * ROUND) begin
            @(posedge clk);
            #3 lines[7] = ~lines[7];
        end
        if (greens < 2 * ROUND - 4) begin
            $display("FAIL: green for only %0d of %0d clocks while a line toggles", greens, 2 * ROUND);
            $finish;
        end
        repeat (GREEN + 8) @(negedge clk);
        blues = 0;
        greens = 0;
        repeat (2 * ROUND) @(negedge clk);
        if (greens != 0 || blues != 2 * FLASH) begin
            $display("FAIL: after the changes, green %0d and blue %0d clocks in two rounds", greens, blues);
            $finish;
        end

        $display("PASS");
        $finish;
    end

endmodule

`default_nettype wire
