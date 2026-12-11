// SPDX-License-Identifier: Apache-2.0
//
// Checks blink_top in a simulator, with steps of four clocks: the light goes red, green, blue,
// off and round again, never two colours at once, and every other output stays low. It ends
// with "PASS" or stops at the first thing that is wrong.
//
//   iverilog -g2005 -o blink_tb.vvp gateware/blink/sim/blink_tb.v gateware/blink/rtl/blink_top.v
//   vvp blink_tb.vvp

`timescale 1ns / 1ps
`default_nettype none

module blink_tb;

    localparam STEP_BITS = 2;
    localparam STEP = 1 << STEP_BITS;

    reg clk = 1'b0;
    always #10 clk = ~clk;  // 50 MHz

    wire       led_red_n;
    wire       led_green_n;
    wire       led_blue_n;
    wire [3:0] pwm_out;
    wire       hspi_clk_out;
    wire       hspi_request_out;
    wire       hspi_valid_out;
    wire       hspi_ready_out;

    blink_top #(
        .STEP_BITS(STEP_BITS)
    ) dut (
        .clk_50m(clk),
        .led_red_n(led_red_n),
        .led_green_n(led_green_n),
        .led_blue_n(led_blue_n),
        .pwm_out(pwm_out),
        .hspi_clk_out(hspi_clk_out),
        .hspi_request_out(hspi_request_out),
        .hspi_valid_out(hspi_valid_out),
        .hspi_ready_out(hspi_ready_out)
    );

    // The three colour pins as {red, green, blue}, a colour being on while its bit is 0.
    wire [2:0] light_n = {led_red_n, led_green_n, led_blue_n};

    integer cycle;
    reg [2:0] want_n;

    initial begin
        // Two rounds of the four steps, checked on each falling edge of the clock, when the
        // outputs have settled.
        for (cycle = 0; cycle < 2 * 4 * STEP; cycle = cycle + 1) begin
            @(negedge clk);
            // On the falling edge after `cycle + 1` rising edges the counter holds cycle + 1.
            case (((cycle + 1) / STEP) % 4)
                0: want_n = 3'b011;  // red
                1: want_n = 3'b101;  // green
                2: want_n = 3'b110;  // blue
                default: want_n = 3'b111;  // off
            endcase
            if (light_n !== want_n) begin
                $display("FAIL clock %0d: the light is %b, want %b", cycle, light_n, want_n);
                $finish;
            end
            if (pwm_out !== 4'b0000) begin
                $display("FAIL clock %0d: a PWM output is not low (%b)", cycle, pwm_out);
                $finish;
            end
            if ({hspi_clk_out, hspi_request_out, hspi_valid_out, hspi_ready_out} !== 4'b0000) begin
                $display("FAIL clock %0d: a line to the MCU is not low", cycle);
                $finish;
            end
        end
        $display("PASS");
        $finish;
    end

endmodule

`default_nettype wire
