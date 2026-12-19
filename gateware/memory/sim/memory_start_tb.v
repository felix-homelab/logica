// SPDX-License-Identifier: Apache-2.0
//
// The start of the memory's clocks and the PHY's cells (rtl/memory_clocks.v, README.md,
// "Loads that go wrong"), on our stand-ins for the PLL, the I/O clock buffer and divider and
// the serialiser (sim/start_models.v), which start as the facts in PROVENANCE.md say the
// suite's do. sim/check.sh runs it.
//
// Each start drives eight serialisers, six on the one I/O clock and two on the other, each
// with the same word (a single 1 in slot 0) and its reset reaching it SKEW later than the
// one before, as the fabric's routing does. Their pins must then be the same at every slot:
// a cell that started an I/O clock after the others puts its 1 two slots later. With the start
// as it was (GATED = 0) the resets reach the cells over more than an I/O clock, so some must
// start late, and the testbench requires that it sees this (else it could not see it at all);
// with the gated start (GATED = 1) not one slot may differ.

`timescale 1ns / 1ps
`default_nettype none

module memory_start_tb;

    localparam CELLS = 8;
    localparam real SKEW = 0.4;         // ns between one cell's reset and the next one's

    reg clk_50m = 1'b0;
    always #10 clk_50m = !clk_50m;

    GTP_GRS GRS_INST (.GRS_N(1'b1));

    wire [CELLS-1:0] pin_old, pin_new;
    wire ready_old, ready_new;
    start #(.GATED(0), .CELLS(CELLS), .SKEW(SKEW)) old (.clk_50m(clk_50m), .pin(pin_old), .ready(ready_old));
    start #(.GATED(1), .CELLS(CELLS), .SKEW(SKEW)) gated (.clk_50m(clk_50m), .pin(pin_new), .ready(ready_new));

    // every slot, a little after the I/O clock's edge that begins it, once the logic of each
    // has been told to begin
    integer slots_old = 0, slots_new = 0, split_old = 0, split_new = 0, ones_new = 0;
    always @(old.clk_io) if (ready_old) begin
        #0.3;
        slots_old = slots_old + 1;
        if (pin_old != {CELLS{1'b0}} && pin_old != {CELLS{1'b1}}) split_old = split_old + 1;
    end
    always @(gated.clk_io) if (ready_new) begin
        #0.3;
        slots_new = slots_new + 1;
        if (pin_new != {CELLS{1'b0}} && pin_new != {CELLS{1'b1}}) split_new = split_new + 1;
        if (pin_new == {CELLS{1'b1}}) ones_new = ones_new + 1;
    end

    initial begin
        wait (ready_old && ready_new);
        #2000;
        $display("as it was: %0d of %0d slots with the cells apart", split_old, slots_old);
        $display("gated:     %0d of %0d slots with the cells apart, %0d slots with every cell's 1",
                 split_new, slots_new, ones_new);
        if (split_old == 0)
            $display("FAIL: the start as it was did not show cells apart, so the test cannot see it");
        else if (split_new != 0)
            $display("FAIL: with the gated start cells still start apart");
        else if (ones_new == 0)
            $display("FAIL: with the gated start no word came out");
        else
            $display("PASS");
        $finish;
    end

    initial begin
        #400000;
        $display("FAIL: the clocks did not start");
        $finish;
    end

endmodule

// one start: the clocks and eight serialisers whose resets come SKEW apart
module start #(
    parameter GATED = 1,
    parameter CELLS = 8,
    parameter real SKEW = 0.4
) (
    input  wire             clk_50m,
    output wire [CELLS-1:0] pin,
    output wire             ready
);
    wire clk, clk_io, clk_io_a, io_rst;
    memory_clocks #(.GATED(GATED)) clocks (.clk_50m(clk_50m), .clk(clk), .clk_io(clk_io),
        .clk_io_a(clk_io_a), .io_rst(io_rst), .ready(ready));

    genvar k;
    generate
        for (k = 0; k < CELLS; k = k + 1) begin : each
            wire late_rst;
            assign #(SKEW * k) late_rst = io_rst;
            GTP_OSERDES #(.OSERDES_MODE("OSER8"), .WL_EXTEND("FALSE"), .GRS_EN("TRUE"), .LRS_EN("TRUE"), .TSDDR_INIT(1'b0)) ser (
                .DO(pin[k]), .TQ(), .DI(8'b0000_0001), .TI(4'd0), .RCLK(clk),
                .SERCLK(k < CELLS - 2 ? clk_io : clk_io_a), .OCLK(1'b0), .RST(late_rst));
        end
    endgenerate
endmodule

`default_nettype wire
