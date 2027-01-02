// SPDX-License-Identifier: Apache-2.0
// The pads' part of a trial top (release449.py), lifted out of it by check_pads.sh: low in the window only, on
// the pins of RELEASED only, and every pin pulled up or driven from outside is as outside before and after.
`timescale 1ns / 1ps
`default_nettype none
module GTP_OSC_E1 #(parameter CLK_DIV = 2) (output reg CLKOUT, input wire EN, input wire RST_N);
    initial CLKOUT = 0; always #(1.25 * CLK_DIV) CLKOUT = !CLKOUT;
endmodule
module pads_tb;
    parameter [31:0] MASK = 32'hffffffff;
    reg clk_50m = 0; always #10 clk_50m = !clk_50m;
    reg ready = 0; wire [31:0] pin; pullup up [31:0] (pin);
    pads dut (.clk_50m(clk_50m), .ready(ready), .input_a(pin));
    integer lows = 0; real from_ = 0, to_ = 0;
    reg [31:0] seen = 32'hffffffff; always @(pin) #0.1 seen = pin;   // past the zero-time change
    always @(seen) if (seen !== 32'hffffffff) begin
        if (seen !== ~MASK) begin $display("FAIL: pins %b", seen); $finish; end
        lows = lows + 1; from_ = $realtime;
    end else if (lows == 1) to_ = $realtime;
    initial begin
        #3000 ready = 1; #1200000;
        ready = 0; #3000 ready = 1; #1200000;
        if (lows != 1 || to_ - from_ != 1000.0) begin $display("FAIL: %0d windows, %0.0f ns", lows, to_ - from_); $finish; end
        $display("PASS: mask %h low once for %0.0f ns, %0.0f ns after the clocks", MASK, to_ - from_, from_ - 3000); $finish;
    end
endmodule
`default_nettype wire
