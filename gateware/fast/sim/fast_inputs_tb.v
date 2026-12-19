// SPDX-License-Identifier: Apache-2.0
//
// sim/fast_tb.v with PATTERN = 0 (the inputs through the lane map), for a simulator that takes
// no parameters from its command line (the build server's); check.sh sets it with -P instead.

`timescale 1ns / 1ps
`default_nettype none

module fast_inputs_tb;
    fast_tb #(.PATTERN(0)) tb ();
endmodule

`default_nettype wire
