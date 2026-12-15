// SPDX-License-Identifier: Apache-2.0
//
// Puts packed_encoder between three pins, so that Pango Design Suite can place and route it
// and say what it costs and how fast it runs (README.md, "Building it for its size and
// speed"). Not a design to load: build.tcl makes no bitstream of it.
//
// Everything the encoder takes comes out of a shift register fed from one pin, and everything
// it gives is folded into one registered bit, so every path that is timed starts and ends in
// a register and none depends on a pin.

`timescale 1ns / 1ps
`default_nettype none

module packer_fit_top #(
    parameter WIDTH = 32
) (
    input  wire clk,
    input  wire serial_in,
    output reg  serial_out
);

    localparam BITS = WIDTH + 64 + 5;

    reg [BITS-1:0] shift;
    always @(posedge clk) shift <= {shift[BITS-2:0], serial_in};

    wire             rst       = shift[0];
    wire             in_valid  = shift[1];
    wire             finish    = shift[2];
    wire             drop      = shift[3];
    wire             out_ready = shift[4];
    wire [63:0]      drop_count = shift[68:5];
    wire [WIDTH-1:0] in_sample = shift[BITS-1:69];

    wire        in_ready;
    wire        cmd_ready;
    wire        out_valid;
    wire [31:0] out_word;
    wire        out_end;

    packed_encoder #(
        .WIDTH(WIDTH)
    ) encoder (
        .clk(clk),
        .rst(rst),
        .in_valid(in_valid),
        .in_sample(in_sample),
        .in_ready(in_ready),
        .finish(finish),
        .drop(drop),
        .drop_count(drop_count),
        .cmd_ready(cmd_ready),
        .out_valid(out_valid),
        .out_word(out_word),
        .out_end(out_end),
        .out_ready(out_ready)
    );

    reg [31:0] word_seen;
    reg [3:0]  flags_seen;
    always @(posedge clk) begin
        word_seen <= out_word;
        flags_seen <= {in_ready, cmd_ready, out_valid, out_end};
        serial_out <= ^{word_seen, flags_seen};
    end

endmodule

`default_nettype wire
