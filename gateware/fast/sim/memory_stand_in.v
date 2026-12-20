// SPDX-License-Identifier: Apache-2.0
//
// For the simulator only: a stand-in for gateware/memory/rtl/memory_buffer.v with the same
// ports, so that sim/fast_tb.v runs the fast design with the memory (MEMORY = 1). Its FIFO is
// the real controller (gateware/memory/rtl/ddr3_fifo.v) on our model of the memory
// (gateware/memory/sim/ddr3_model.v), as gateware/memory/sim/stream_memory_top.v has them, in
// place of the PHY, the pins and the calibration of the reads; the memory's start is shortened,
// and it holds 2^`FAST_MEMORY_BITS words of 16 bytes (2,048: 32 blocks) instead of 512 MB, so
// that a testbench can fill it. Its logic clock is 100 MHz from the PLL's stand-in
// (gateware/stream/rtl/sample_clock.v, sim/fast_models.v). "Calibrated" is the controller's
// start done.

`timescale 1ns / 1ps
`ifndef FAST_MEMORY_BITS
`define FAST_MEMORY_BITS 11
`endif
`default_nettype none

module memory_buffer #(
    parameter [14:0] RTT_NOM = 15'h0004,
    parameter WORD_BITS = `FAST_MEMORY_BITS
) (
    input  wire         clk_50m,
    output wire         clk,
    output wire         ready,
    output wire         calibrated,

    input  wire         wr_valid,
    input  wire [127:0] wr_data,
    output wire         wr_ready,
    output wire         rd_valid,
    output wire [127:0] rd_data,
    input  wire         rd_ready,
    output wire         empty,

    output wire         ddr_ck_p,
    output wire         ddr_ck_n,
    output wire         ddr_cke,
    output wire         ddr_reset_n,
    output wire         ddr_cs_n,
    output wire         ddr_ras_n,
    output wire         ddr_cas_n,
    output wire         ddr_we_n,
    output wire         ddr_odt,
    output wire [2:0]   ddr_ba,
    output wire [14:0]  ddr_a,
    output wire [1:0]   ddr_dm,
    inout  wire [1:0]   ddr_dqs_p,
    inout  wire [1:0]   ddr_dqs_n,
    inout  wire [15:0]  ddr_dq
);

    sample_clock #(.PLL(1)) clocks (.clk_50m(clk_50m), .clk(clk), .ready(ready));

    // the controller loads its first wait in reset: 16 clocks of it once the clock runs
    reg  [3:0] boot = 4'd0;
    always @(posedge clk) if (ready && boot != 4'd15) boot <= boot + 4'd1;

    wire         started, fifo_wr_ready, fifo_rd_valid;
    wire [WORD_BITS:0] used;
    wire         reset_n, cke, cs_n, ras_n, cas_n, we_n, rdvalid;
    wire [2:0]   ba;
    wire [14:0]  a;
    wire [127:0] wrdata, rddata;

    assign calibrated = started;
    assign wr_ready = calibrated && fifo_wr_ready;
    assign rd_valid = calibrated && fifo_rd_valid;
    assign empty = calibrated && used == 0 && !fifo_rd_valid;

    ddr3_fifo #(.WORD_BITS(WORD_BITS), .RESET_CLOCKS(100), .CKE_CLOCKS(250), .RTT_NOM(RTT_NOM)) fifo (
        .clk(clk), .rst(boot != 4'd15), .ready(started),
        .wr_valid(calibrated && wr_valid), .wr_data(wr_data), .wr_ready(fifo_wr_ready),
        .rd_data(rd_data), .rd_valid(fifo_rd_valid), .rd_ready(calibrated && rd_ready), .used(used),
        .mem_reset_n(reset_n), .mem_cke(cke), .mem_cs_n(cs_n), .mem_ras_n(ras_n),
        .mem_cas_n(cas_n), .mem_we_n(we_n), .mem_ba(ba), .mem_a(a), .mem_wrdata(wrdata),
        .mem_rdvalid(rdvalid), .mem_rddata(rddata)
    );

    ddr3_model #(.STORE_BITS(WORD_BITS), .READ_LATENCY(6), .RESET_MIN(400), .CKE_MIN(1000)) memory (
        .clk(clk), .reset_n(reset_n), .cke(cke), .cs_n(cs_n), .ras_n(ras_n), .cas_n(cas_n),
        .we_n(we_n), .ba(ba), .a(a), .wrdata(wrdata), .rdvalid(rdvalid), .rddata(rddata)
    );

    assign {ddr_ck_p, ddr_ck_n, ddr_cke, ddr_reset_n, ddr_cs_n, ddr_ras_n, ddr_cas_n, ddr_we_n,
            ddr_odt} = 9'd0;
    assign ddr_ba = 3'd0;
    assign ddr_a = 15'd0;
    assign ddr_dm = 2'd0;

endmodule

`default_nettype wire
