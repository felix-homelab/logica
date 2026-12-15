// SPDX-License-Identifier: Apache-2.0
//
// Checks tell_top in a simulator, with BIT_BITS = 2, by reading its four lines the way the
// computer does: a new bit whenever the first line changes, a new frame where the second is
// high. Every frame after the first must be 48 bits of 4 clocks each, hold the 37 lines as
// they were when it began and then the mark, and have the fourth line the inverse of the
// third throughout. Lines that change during a frame must show in the next one and not in
// this one. Each of the 37 lines is tried alone, high among low and low among high. The
// light is blue for the first half of a frame and never red or green, and the PWM outputs
// stay low. It ends with "PASS" or stops at the first thing that is wrong.
//
//   iverilog -g2005 -o tell_tb.vvp gateware/tell/sim/tell_tb.v gateware/tell/rtl/tell_top.v
//   vvp tell_tb.vvp

`timescale 1ns / 1ps
`default_nettype none

module tell_tb;

    localparam BIT_BITS = 2;
    localparam BIT = 1 << BIT_BITS;
    localparam [10:0] MARK = 11'h4D3;

    reg clk = 1'b0;
    always #10 clk = ~clk;  // 50 MHz

    reg  [36:0] lines = 37'h1A_5A5A_00FF;
    wire [3:0]  to_mcu;
    wire        led_red_n;
    wire        led_green_n;
    wire        led_blue_n;
    wire [3:0]  pwm_out;

    tell_top #(
        .BIT_BITS(BIT_BITS)
    ) dut (
        .clk_50m(clk),
        .from_mcu(lines[36:32]),
        .mcu_data(lines[31:0]),
        .to_mcu(to_mcu),
        .led_red_n(led_red_n),
        .led_green_n(led_green_n),
        .led_blue_n(led_blue_n),
        .pwm_out(pwm_out)
    );

    // ---- the reader ----
    integer    clocks = 0;      // rising edges so far
    integer    frames = 0;      // whole frames read
    integer    bits = 0;        // bits of the frame in work, this one included
    integer    held = 0;        // clocks the bit in work has lasted
    reg        started = 1'b0;  // a frame's first bit has been seen
    reg        before = 1'b0;   // the first line one clock ago
    reg [47:0] got = 48'd0;
    reg [47:0] last = 48'd0;    // the last whole frame
    reg [36:0] expected = 37'd0;  // what the frame in work must hold
    reg [36:0] at_start = 37'd0;  // the lines when the frame in work began

    task fail(input [8*80-1:0] why);
        begin
            $display("FAIL clock %0d, frame %0d, bit %0d: %0s", clocks, frames, bits - 1, why);
            $finish;
        end
    endtask

    always @(negedge clk) begin
        clocks = clocks + 1;
        if (led_red_n !== 1'b1) fail("red is on");
        if (led_green_n !== 1'b1) fail("green is on");
        if (pwm_out !== 4'b0000) fail("a PWM output is not low");
        if (to_mcu[3] !== !to_mcu[2]) fail("the fourth line is not the inverse of the third");

        if (clocks > 1 && to_mcu[0] !== before) begin
            // a new bit
            if (started && held != BIT) fail("a bit did not last 4 clocks");
            if (to_mcu[1]) begin
                if (started) begin
                    if (bits != 48) fail("a frame is not 48 bits");
                    last = got;
                    frames = frames + 1;
                    // the first frame is sent from the registers' initial values
                    if (frames > 1) begin
                        if (got[47:37] !== MARK) fail("the mark is wrong");
                        if (got[36:0] !== expected) fail("the frame does not hold the lines as they were when it began");
                    end
                end
                started = 1'b1;
                bits = 0;
                expected = at_start;
            end
            if (started) begin
                got[bits] = to_mcu[2];
                bits = bits + 1;
                if (to_mcu[0] !== bits[0] ^ 1'b1) fail("the first line is not the lowest bit of the bit's number");
                if (bits > 48) fail("a frame is longer than 48 bits");
                if (led_blue_n !== !(bits <= 24)) fail("blue is not on for the first half of the frame only");
            end
            held = 0;
        end else if (started && to_mcu[1] !== (bits == 1)) begin
            fail("the second line is high outside bit 0, or low in it");
        end
        held = held + 1;
        before = to_mcu[0];
    end

    // What the design latches for a frame is the lines two clocks before the frame's first
    // bit appears; the tests below only change them well inside a frame.
    always @(posedge clk) if (dut.bit_ends && dut.number == 6'd47) at_start <= dut.lines_now;

    task wait_frames(input integer count);
        integer target;
        begin
            target = frames + count;
            while (frames < target) @(negedge clk);
        end
    endtask

    // Changes the lines in the middle of a frame and checks that the frame in work is still
    // read as it began, and the next as the lines are now.
    task set_lines(input [36:0] value);
        begin
            while (bits != 20) @(negedge clk);
            lines = value;
            wait_frames(2);
            if (last[36:0] !== value) fail("the lines' new levels are not in the next frame");
        end
    endtask

    integer line;
    initial begin
        wait_frames(3);
        if (last[36:0] !== 37'h1A_5A5A_00FF) fail("the lines' first levels are not sent");
        set_lines(37'd0);
        for (line = 0; line < 37; line = line + 1) begin
            set_lines(37'd1 << line);
        end
        set_lines({37{1'b1}});
        for (line = 0; line < 37; line = line + 1) begin
            set_lines(~(37'd1 << line));
        end
        $display("PASS");
        $finish;
    end

    initial begin
        #100_000_000;
        $display("FAIL: the check did not end");
        $finish;
    end

endmodule

`default_nettype wire
