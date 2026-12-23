// SPDX-License-Identifier: Apache-2.0
//
// Puts fast_trigger between three pins, so that Pango Design Suite can place and route it and say
// what it costs and how fast it runs (README.md, "The trigger"). Not a design to load:
// build_trigger.tcl makes no bitstream of it.
//
// Everything the trigger takes comes out of a shift register fed from one pin, and everything it
// gives is folded into one registered bit, so every path that is timed starts and ends in a
// register and none depends on a pin. Of the registers and LUTs the suite counts for the whole,
// the shift register's 306 and the 30 of the folding are not the trigger's.

`timescale 1ns / 1ps
`default_nettype none

module trigger_fit_top (
    input  wire clk,
    input  wire serial_in,
    output reg  serial_out
);

    reg [305:0] shift;
    always @(posedge clk) shift <= {shift[304:0], serial_in};

    wire [6:0]  table_at;
    wire        fired;
    wire [15:0] fired_at;
    wire [4:0]  level;
    fast_trigger trigger (
        .clk(clk), .active(shift[0]), .from(shift[13:1]), .count(shift[17:14]),
        .samples(shift[273:18]), .table_at(table_at), .table_word(shift[305:274]),
        .fired(fired), .fired_at(fired_at), .level(level));

    reg [28:0] seen;
    always @(posedge clk) begin
        seen <= {table_at, fired, fired_at, level};
        serial_out <= ^seen;
    end

endmodule

`default_nettype wire
