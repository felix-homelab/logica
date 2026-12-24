// SPDX-License-Identifier: Apache-2.0
//
// Writes down what goes into the packer of the test build with blocks of changes and what comes out
// of it (sim/fast_tb.v with CHANGES = 1), for `changes_check`, an example of the protocol crate: it
// tells the reference (`packed::ChangesEncoder`) the same words at the same clocks and compares every
// block bit for bit. `+went=<file>` and `+came=<file>` as gateware/packer/sim/changes_packer_tb.v
// writes them: a kind (0 a word, 1 a word that begins a block, 2 a capture begins, 3 it ends, 4 a word
// the packer dropped), the clocks since the word before, and the word.

`timescale 1ns / 1ps
`default_nettype none

module changes_spy (
    input wire        clk,
    input wire        active,
    input wire        in_valid,
    input wire [31:0] in_word,
    input wire        in_cut,
    input wire [31:0] lost,
    input wire        out_valid,
    input wire [31:0] out_word
);
    reg [1023:0] went_name, came_name;
    integer went, came, i;
    initial begin
        if (!$value$plusargs("went=%s", went_name)) went_name = "went.hex";
        if (!$value$plusargs("came=%s", came_name)) came_name = "came.hex";
        went = $fopen(went_name, "w");
        came = $fopen(came_name, "w");
    end

    // `lost` says that a word was dropped four clocks after the word came, so each is held back
    reg [51:0] late [0:5];
    reg [5:0]  held = 6'd0;
    reg [15:0] idle = 16'd0;
    reg        active_was = 1'b0;
    reg [31:0] lost_was = 32'd0;
    always @(posedge clk) begin
        if (out_valid) $fwrite(came, "%h\n", out_word);
        if (held[5]) $fwrite(went, "%h\n", late[5]);
        for (i = 5; i > 0; i = i - 1) late[i] = late[i - 1];
        if (lost != lost_was) begin
            // (what was in place 3 has just moved to place 4)
            if (!held[3] || late[4][51:49] != 3'd0) begin
                $display("FAIL: the packer dropped a word, and none was there");
                $finish;
            end
            late[4][51:48] = 4'd4;
        end
        lost_was <= lost;
        held <= {held[4:0], active != active_was || active && in_valid};
        idle <= active && !in_valid ? idle + 16'd1 : 16'd0;
        active_was <= active;
        if (active && !active_was) begin
            late[0] = {4'd2, 48'd0};
            if (in_valid) begin
                $display("FAIL: a word in the clock the capture begins, which the file cannot say");
                $finish;
            end
        end else if (!active) late[0] = {4'd3, 48'd0};
        else late[0] = {3'd0, in_cut, idle, in_word};
    end
endmodule

`default_nettype wire
