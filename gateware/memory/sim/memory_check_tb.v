// SPDX-License-Identifier: Apache-2.0
//
// The memory's long test (rtl/memory_check.v) on the FIFO (rtl/ddr3_fifo.v) and our model of
// the memory (ddr3_model.v), with a PHY that gets every bit right: it has to calibrate, fill and
// empty the memory over and over and find no bad word. With BREAK set, one bit of one pin is
// turned over in every word read after the calibration, and it has to find that pin and only it.

`timescale 1ns/1ps
`default_nettype none

module memory_check_tb;
    parameter WORD_BITS = 14;
    parameter READ_LATENCY = 6;
    parameter BREAK = 0;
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

    // after the calibration, with BREAK, pin 5's third beat reads back turned over
    wire broken = BREAK && check.state >= 3'd5;
    assign rddata_seen = rddata ^ (broken ? 128'd1 << (16*2 + BROKEN_PIN) : 128'd0);

    memory_check #(.WORD_BITS(WORD_BITS)) check (
        .clk(clk), .started(ready),
        .wr_valid(wr_valid), .wr_data(wr_data), .wr_ready(wr_ready),
        .rd_data(rd_data), .rd_valid(rd_valid), .rd_ready(rd_ready), .used(used),
        .read_shift(read_shift), .read_latency(read_latency), .report(report)
    );

    integer fills = 0;
    always @(posedge clk) if (check.state == 3'd6 && used == 0 && !rd_valid) fills <= fills + 1;

    initial begin
        repeat (10) @(posedge clk);
        rst <= 1'b0;
        repeat (400000) @(posedge clk);
        $display("calibrated: latency %0d, pins %h; %0d words checked, %0d bad (%0d on pins 0 to 7, %0d on 8 to 15), bad pins %h",
                 read_latency, check.found, check.checked, check.bad, check.bad_low, check.bad_high, check.bad_pins);
        if (check.state < 3'd5)
            $display("FAIL: the calibration did not end");
        else if (check.checked < 4 * (1 << WORD_BITS))
            $display("FAIL: fewer than four fills checked");
        else if (!BREAK && (check.bad != 0 || check.bad_pins != 0))
            $display("FAIL: bad words where every bit was right");
        else if (BREAK && (check.bad != check.checked || check.bad_low != check.checked
                           || check.bad_high != 0 || check.bad_pins != 16'd1 << BROKEN_PIN))
            $display("FAIL: the turned-over bit was not found where it was");
        else
            $display("PASS");
        $finish;
    end
endmodule

`default_nettype wire
