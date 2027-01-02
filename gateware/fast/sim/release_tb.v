// SPDX-License-Identifier: Apache-2.0
//
// Checks rtl/pin_release.v: one window of the right length, none before the clocks are steady, none
// again whatever happens afterwards, and an end to it when either clock stops in its middle.
// +stop50 and +stopown stop a clock in the window, +noown never starts the FPGA's own oscillator,
// +shaky takes `steady` away again before the window.

`timescale 1ns / 1ps
`default_nettype none

module release_tb;
    parameter SETTLE = 500;
    parameter WINDOW = 50;
    parameter OWN_HALF = 50.0;      // ns: half a period of the FPGA's own oscillator

    reg clk_50m = 0, clk_own = 0, run_50 = 1, run_own = 1, steady = 0;
    always #10 if (run_50) clk_50m = !clk_50m;
    always #(OWN_HALF) if (run_own) clk_own = !clk_own;

    wire low;
    pin_release #(.SETTLE(SETTLE), .WINDOW(WINDOW)) dut (
        .clk_50m(clk_50m), .clk_own(clk_own), .steady(steady), .low(low));
    wire pin = low ? 1'b0 : 1'bz;
    pullup (pin);

    integer windows = 0;
    real began = 0, lasted = 0, since = 0;
    always @(posedge low) begin windows = windows + 1; began = $realtime; end
    always @(negedge low) lasted = $realtime - began;
    always @(low) if (low === 1'bx) begin $display("FAIL: unknown"); $finish; end

    task bad(input [8*40-1:0] why); begin $display("FAIL: %0s (%0d windows, %0.0f ns)", why, windows, lasted); $finish; end endtask

    initial begin
        if ($test$plusargs("noown")) run_own = 0;
        #1000;
        if (pin !== 1'b1 || windows != 0) bad("low before the clocks were steady");
        steady = 1; since = $realtime;
        if ($test$plusargs("shaky")) begin
            #(SETTLE * 20 / 2) steady = 0; #200 steady = 1; since = $realtime;
        end
        if ($test$plusargs("noown")) begin
            #(SETTLE * 20 + WINDOW * 100 + 20000);
            if (windows != 0) bad("a window without the own oscillator");
            run_own = 1;
            #(WINDOW * 100 + 20000);
            if (windows != 0) bad("a late window");
            $display("PASS: no window without the own oscillator"); $finish;
        end
        fork : first
            begin @(posedge low); disable first; end
            begin #(SETTLE * 20 + 20000) bad("no window"); end
        join
        if (began - since < SETTLE * 20) bad("too early");
        #1 if (pin !== 1'b0) bad("the pin is not low");
        if ($test$plusargs("stop50") || $test$plusargs("stopown")) begin
            #(WINDOW * 10);
            if ($test$plusargs("stop50")) run_50 = 0; else run_own = 0;
            #(WINDOW * 20 * 6 + 20000);
            if (low !== 1'b0) bad("still low after a clock stopped");
            if (lasted > WINDOW * 20 * 5 + 10000) bad("too long after a clock stopped");
            run_50 = 1; run_own = 1;
        end else begin
            #(WINDOW * 20 * 2);
            if (lasted < WINDOW * 20 - 1 || lasted > WINDOW * 20 + 1) bad("wrong length");
        end
        // afterwards nothing opens it again
        repeat (20) begin steady = !steady; #(SETTLE * 20 + 3000); end
        if (windows != 1 || low !== 1'b0) bad("a second window");
        $display("PASS: one window of %0.0f ns, %0.0f ns after the clocks were steady", lasted, began - since);
        $finish;
    end
endmodule

`default_nettype wire
