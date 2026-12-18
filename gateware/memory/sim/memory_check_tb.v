// SPDX-License-Identifier: Apache-2.0
//
// The memory's long test (rtl/memory_check.v) on the FIFO (rtl/ddr3_fifo.v) and our model of
// the memory (ddr3_model.v), with a PHY that gets every bit right: it has to calibrate, fill and
// empty the memory over and over and find no bad word. With BREAK 1, one bit of one pin is
// turned over in every word read after the calibration, and it has to find that pin and only it.
// With BREAK 2 that bit is turned over from the start, so that no latency gives every pin a
// slot: it has to test anyway, at the latency where the most pins found one. With SWEEP, the
// strobe sweep: it has to step through the delays, each with every pin found and no bad word.
// With MIXED, the long test writing and reading at once: it has to read while it fills and
// write while it empties, and still find no bad word.
// With BREAK 3 that bit is turned over only in the words that try the calibration: every pin
// has a slot and the test finds no bad word, and it must still say that it did not pass.

`timescale 1ns/1ps
`default_nettype none

module memory_check_tb;
    parameter WORD_BITS = 14;
    parameter READ_LATENCY = 6;
    parameter BREAK = 0;
    parameter SWEEP = 0;
    parameter MIXED = 0;
    localparam BROKEN_PIN = 5;

    reg clk = 1'b0;
    always #5 clk = !clk;

    reg rst = 1'b1;
    wire ready, wr_valid, wr_ready, rd_valid, rd_ready;
    wire [127:0] wr_data, rd_data;
    wire [WORD_BITS:0] used;
    wire [63:0] read_shift;
    wire [3:0] read_latency;
    wire [31:0] report;
    wire passed;

    wire reset_n, cke, cs_n, ras_n, cas_n, we_n, rdvalid;
    wire [2:0] ba;
    wire [14:0] a;
    wire [127:0] wrdata, rddata, rddata_seen;

    ddr3_fifo #(.WORD_BITS(WORD_BITS)) fifo (
        .clk(clk), .rst(rst), .ready(ready),
        .wr_valid(wr_valid), .wr_data(wr_data), .wr_ready(wr_ready),
        .rd_data(rd_data), .rd_valid(rd_valid), .rd_ready(rd_ready), .used(used),
        .mem_reset_n(reset_n), .mem_cke(cke), .mem_cs_n(cs_n), .mem_ras_n(ras_n),
        .mem_cas_n(cas_n), .mem_we_n(we_n), .mem_ba(ba), .mem_a(a), .mem_wrdata(wrdata),
        .mem_rdvalid(rdvalid), .mem_rddata(rddata_seen)
    );

    ddr3_model #(.STORE_BITS(WORD_BITS), .READ_LATENCY(READ_LATENCY)) memory (
        .clk(clk), .reset_n(reset_n), .cke(cke), .cs_n(cs_n), .ras_n(ras_n), .cas_n(cas_n),
        .we_n(we_n), .ba(ba), .a(a), .wrdata(wrdata), .rdvalid(rdvalid), .rddata(rddata)
    );

    // pin 5's third beat reads back turned over: after the calibration, or from the start
    wire testing = check.state == 4'd5 || check.state == 4'd6;
    wire broken = (BREAK == 1 && testing) || BREAK == 2 || (BREAK == 3 && check.state >= 4'd8);
    assign rddata_seen = rddata ^ (broken ? 128'd1 << (16*2 + BROKEN_PIN) : 128'd0);

    memory_check #(.WORD_BITS(WORD_BITS), .WRITE_SWEEP(SWEEP), .SWEEP_BITS(10), .MIXED(MIXED),
                   .VERIFY_BITS(10)) check (
        .clk(clk), .started(ready),
        .wr_valid(wr_valid), .wr_data(wr_data), .wr_ready(wr_ready),
        .rd_data(rd_data), .rd_valid(rd_valid), .rd_ready(rd_ready), .used(used),
        .read_shift(read_shift), .read_latency(read_latency), .passed(passed), .report(report)
    );

    integer fills = 0;
    // the sweep's reports: how many, and whether one had a pin without a slot or a bad word
    integer steps = 0;
    reg step_bad = 1'b0;
    always @(posedge clk) if (check.state == 4'd7 && check.count == 8'd19) begin
        steps <= steps + 1;
        if (report[31:28] != 4'h7 || report[27:21] != steps[6:0] || report[20:19] != 2'b11
            || report[18:0] != 0)
            step_bad <= 1'b1;
    end
    always @(posedge clk) if (check.state == 4'd6 && used == 0 && !rd_valid) fills <= fills + 1;
    // with MIXED: words read while filling and written while emptying
    integer read_filling = 0, written_emptying = 0;
    always @(posedge clk) begin
        if (check.state == 4'd5 && rd_valid && rd_ready) read_filling <= read_filling + 1;
        if (check.state == 4'd6 && wr_valid && wr_ready) written_emptying <= written_emptying + 1;
    end

    initial begin
        repeat (10) @(posedge clk);
        rst <= 1'b0;
        repeat (400000) @(posedge clk);
        $display("calibration: %0s", passed ? "passed" : "not passed");
        $display("calibrated: latency %0d, pins %h; %0d words checked, %0d bad (%0d on pins 0 to 7, %0d on 8 to 15), bad pins %h",
                 read_latency, check.found, check.checked, check.bad, check.bad_low, check.bad_high, check.bad_pins);
        if (SWEEP) begin
            $display("sweep: %0d settings reported", steps);
            if (steps < 20) $display("FAIL: fewer than 20 settings");
            else if (step_bad) $display("FAIL: a setting with a pin unfound, a bad word or the wrong delay");
            else $display("PASS");
        end else if (!testing)
            $display("FAIL: the calibration did not end");
        else if (passed != (BREAK < 2))
            $display("FAIL: the calibration %0s", passed ? "passed with a bit wrong" : "did not pass");
        else if (check.checked < 4 * (1 << WORD_BITS))
            $display("FAIL: fewer than four fills checked");
        else if (MIXED && (read_filling < (1 << WORD_BITS) || written_emptying < (1 << (WORD_BITS - 4))))
            $display("FAIL: it did not read while filling (%0d) and write while emptying (%0d)",
                     read_filling, written_emptying);
        else if (!MIXED && (read_filling != 0 || written_emptying != 0))
            $display("FAIL: it read while filling or wrote while emptying");
        else if ((BREAK == 0 || BREAK == 3) && (check.bad != 0 || check.bad_pins != 0))
            $display("FAIL: bad words where every bit was right");
        else if (BREAK == 2 && check.found != ~(16'd1 << BROKEN_PIN))
            $display("FAIL: the calibration did not take the latency with the most pins");
        else if ((BREAK == 1 || BREAK == 2) && (check.bad != check.checked || check.bad_low != check.checked
                           || check.bad_high != 0 || check.bad_pins != 16'd1 << BROKEN_PIN))
            $display("FAIL: the turned-over bit was not found where it was");
        else
            $display("PASS");
        $finish;
    end
endmodule

`default_nettype wire
