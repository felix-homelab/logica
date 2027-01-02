// SPDX-License-Identifier: Apache-2.0
//
// Puts wide_packer between four pins, as words_fit_top does the packers that send a word a clock, for
// its size and speed with its two clocks (README.md, "128 bits a clock"). Not a design to load: no
// bitstream is made.

`timescale 1ns / 1ps
`default_nettype none

module wide_fit_top (
    input  wire clk,
    input  wire clk_out,
    input  wire serial_in,
    output reg  serial_out
);

    localparam BITS = 39;
    reg [BITS-1:0] shift = {BITS{1'b0}};
    always @(posedge clk) shift <= {shift[BITS-2:0], serial_in};
    reg         restart = 1'b0, out_ready = 1'b0;
    always @(posedge clk_out) {restart, out_ready} <= {out_ready, shift[0]};

    wire        done, out_valid, out_idle;
    wire [31:0] lost;
    wire [127:0] out_data;
    wide_packer packer (
        .clk(clk), .active(shift[0]), .width(shift[2:1]), .fold(shift[4:3]), .in_valid(shift[5]),
        .in_word(shift[38:7]), .in_cut(shift[6]), .in_easy(1'b0), .easy_from(4'd15), .done(done), .lost(lost),
        .clk_out(clk_out), .restart(restart), .out_valid(out_valid), .out_data(out_data),
        .out_ready(out_ready), .out_idle(out_idle));

    reg         seen = 1'b0;
    reg [129:0] out_seen = 130'd0;
    reg [7:0]   folded = 8'd0;
    integer i;
    always @(posedge clk) seen <= ^{done, lost};
    always @(posedge clk_out) begin
        out_seen <= {out_valid, out_idle, out_data};
        for (i = 0; i < 8; i = i + 1) folded[i] <= ^out_seen[16*i +: 16];
        serial_out <= ^{folded, out_seen[129:128], seen};
    end

endmodule

`default_nettype wire
