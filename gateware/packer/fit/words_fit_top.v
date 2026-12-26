// SPDX-License-Identifier: Apache-2.0
//
// Puts a packer that takes a word a clock between three pins, as packer_fit_top does packed_encoder:
// word_packer, or with CHANGES = 1 changes_packer, so that the two can be compared for their size
// and speed (README.md, "Blocks of changes, a trial"). Not a design to load: no bitstream is made.

`timescale 1ns / 1ps
`default_nettype none

module words_fit_top #(
    parameter CHANGES = 0
) (
    input  wire clk,
    input  wire serial_in,
    output reg  serial_out
);

    localparam BITS = 40;

    reg [BITS-1:0] shift;
    always @(posedge clk) shift <= {shift[BITS-2:0], serial_in};

    wire        active   = shift[0];
    wire [1:0]  width    = shift[2:1];
    wire        in_valid = shift[3];
    wire        in_cut   = shift[4];
    wire        out_room = shift[5];
    wire [31:0] in_word  = shift[37:6];

    wire        out_valid;
    wire        done;
    wire [31:0] out_word;
    wire [31:0] lost;

    generate if (CHANGES != 0) begin : with_changes
        changes_packer packer (
            .clk(clk), .active(active), .width(width), .fold(shift[39:38]), .in_valid(in_valid),
            .in_word(in_word), .in_cut(in_cut), .out_valid(out_valid), .out_word(out_word),
            .out_room(out_room), .done(done), .lost(lost)
        );
    end else begin : with_runs
        word_packer packer (
            .clk(clk), .active(active), .width(width), .in_valid(in_valid), .in_word(in_word),
            .in_cut(in_cut), .out_valid(out_valid), .out_word(out_word), .out_room(out_room),
            .done(done), .lost(lost)
        );
    end endgenerate

    reg [65:0] seen;
    always @(posedge clk) begin
        seen <= {out_valid, done, out_word, lost};
        serial_out <= ^seen;
    end

endmodule

// the same with blocks of changes, as a top of its own
module changes_fit_top (
    input  wire clk,
    input  wire serial_in,
    output wire serial_out
);
    words_fit_top #(.CHANGES(1)) fit (.clk(clk), .serial_in(serial_in), .serial_out(serial_out));
endmodule

`default_nettype wire
