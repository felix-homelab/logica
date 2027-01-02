// SPDX-License-Identifier: Apache-2.0
//
// The input pins of a top, low for 1 us once after the design has started (rtl/pin_release.v has
// the window and why; issue #449). Otherwise they are inputs: the value driven is a constant 0
// and the enable is 0 from the configuration on. The second pins of the inputs are not driven.
//
// What a connected circuit sees: the pin is behind about 95 kOhm (measured on one DLA-32 Plus,
// README.md, "Inputs held high"), so a wire at 3.3 V gives about 35 uA for that microsecond.
//
// The permit's clock is the FPGA's own oscillator (GTP_OSC_E1, 400 MHz by the suite's model,
// divided by 40), which does not depend on the board's.

`default_nettype none

module input_release #(
    parameter CHANNELS = 32,
    parameter SETTLE = 50_000,      // 1 ms
    parameter WINDOW = 50           // 1 us
) (
    input  wire                clk_50m,
    input  wire                steady,      // the clocks run
    inout  wire [CHANNELS-1:0] pins
);

    wire clk_own, low;
    GTP_OSC_E1 #(.CLK_DIV(40)) own (.CLKOUT(clk_own), .EN(1'b1), .RST_N(1'b1));
    pin_release #(.SETTLE(SETTLE), .WINDOW(WINDOW)) window (
        .clk_50m(clk_50m), .clk_own(clk_own), .steady(steady), .low(low));
    assign pins = low ? {CHANNELS{1'b0}} : {CHANNELS{1'bz}};

endmodule

`default_nettype wire
