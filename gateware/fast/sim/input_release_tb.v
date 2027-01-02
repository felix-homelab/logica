// SPDX-License-Identifier: Apache-2.0
//
// Checks rtl/input_release.v: every pin is low once for 1 us, 1 ms after the clocks run, and is as its
// wire is before and after, also when the clocks are unsteady later. The wires are a pull-up, as
// a wire at 3.3 V behind the input's resistor is.

`timescale 1ns / 1ps
`default_nettype none

// The FPGA's own oscillator: 400 MHz divided by CLK_DIV.
module GTP_OSC_E1 #(parameter CLK_DIV = 2) (output reg CLKOUT, input wire EN, input wire RST_N);
    initial CLKOUT = 0;
    always #(1.25 * CLK_DIV) CLKOUT = EN && RST_N && !CLKOUT;
endmodule

module input_release_tb;
    parameter CHANNELS = 32;
    localparam [CHANNELS-1:0] HIGH = {CHANNELS{1'b1}};

    reg clk_50m = 0, steady = 0;
    always #10 clk_50m = !clk_50m;
    wire [CHANNELS-1:0] pins;
    pullup wires [CHANNELS-1:0] (pins);
`ifdef LIFTED
    lifted dut (.clk_50m(clk_50m), .ready(steady), .input_a(pins));     // as a top has it
`else
    input_release #(.CHANNELS(CHANNELS)) dut (.clk_50m(clk_50m), .steady(steady), .pins(pins));
`endif

    // past the moment in which a pin is neither
    reg [CHANNELS-1:0] seen = HIGH;
    always @(pins) #0.1 seen = pins;
    integer lows = 0;
    real began = 0, ended = 0;
    always @(seen)
        if (seen === {CHANNELS{1'b0}}) begin lows = lows + 1; began = $realtime; end
        else if (seen === HIGH) begin if (lows > 0) ended = $realtime; end
        else begin $display("FAIL: only some pins are low: %b", seen); $finish; end

    initial begin
        #3000 steady = 1;
        #1200000 steady = 0;
        #3000 steady = 1;
        #1200000;
        if (lows != 1 || ended - began != 1000.0 || began < 1003000.0)
            $display("FAIL: low %0d times, %0.0f ns, at %0.0f ns", lows, ended - began, began);
        else
            $display("PASS: %0d pins low once for %0.0f ns, %0.0f ns after the clocks ran", CHANNELS, ended - began, began - 3000);
        $finish;
    end
endmodule

`default_nettype wire
