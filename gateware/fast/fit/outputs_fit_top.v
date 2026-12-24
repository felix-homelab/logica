// SPDX-License-Identifier: Apache-2.0
//
// Puts fast_outputs on the four output pins with one pin for everything it takes, so that Pango
// Design Suite can place and route it and say what it costs and how fast it runs (README.md, "The
// outputs"). Not a design to load: build_outputs.tcl makes no bitstream of it.
//
// What it takes comes out of a shift register fed from one pin, so every path that is timed starts
// and ends in a register or an output cell. Of the registers the suite counts for the whole, the
// shift register's 231 are not the outputs'.

`timescale 1ns / 1ps
`default_nettype none

module outputs_fit_top (
    input  wire       clk,
    input  wire       serial_in,
    output wire [3:0] pwm_out
);

    reg [230:0] shift;
    always @(posedge clk) shift <= {shift[229:0], serial_in};

    fast_outputs outputs (
        .clk(clk), .ready(shift[0]), .change(shift[1]), .align(shift[2]), .on(shift[6:3]),
        .period(shift[118:7]), .high(shift[230:119]), .pwm_out(pwm_out));

endmodule

`default_nettype wire
