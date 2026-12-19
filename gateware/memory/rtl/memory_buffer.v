// SPDX-License-Identifier: Apache-2.0
//
// The board's DDR3 as a FIFO of 128-bit words for a capture design (README.md, "Blocks through
// the memory"): its clocks (rtl/memory_clocks.v), the controller (rtl/ddr3_fifo.v), the PHY
// (rtl/ddr3_phy.v) and the calibration of the reads (rtl/memory_check.v, HAND_OVER), which has
// the FIFO until it is done and then lets go of it, empty. Until then the FIFO's side here
// takes nothing and gives nothing, and says it is empty only once calibrated.
//
// `clk` is the memory's logic clock, 100 MHz divided from its I/O clock; the design that uses
// the FIFO runs on it, and may sample on it, once `ready`.

`default_nettype none

module memory_buffer #(
    parameter [14:0] RTT_NOM = 15'h0004 // the memory's termination, 60 ohms (rtl/ddr3_fifo.v)
) (
    input  wire         clk_50m,
    output wire         clk,
    output wire         ready,          // the clocks run
    output wire         calibrated,     // the FIFO is the design's

    input  wire         wr_valid,
    input  wire [127:0] wr_data,
    output wire         wr_ready,
    output wire         rd_valid,
    output wire [127:0] rd_data,
    input  wire         rd_ready,
    output wire         empty,          // nothing in it, nor on its way out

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

    wire clk_io, clk_io_a, io_rst;
    memory_clocks clocks (.clk_50m(clk_50m), .clk(clk), .clk_io(clk_io), .clk_io_a(clk_io_a), .io_rst(io_rst), .ready(ready));
    wire rst = !ready;

    wire         started, fifo_wr_valid, fifo_wr_ready, fifo_rd_valid, fifo_rd_ready, rdvalid;
    wire [127:0] fifo_wr_data, wrdata, rddata;
    wire [25:0]  used;
    wire         reset_n, cke, cs_n, ras_n, cas_n, we_n;
    wire [2:0]   ba;
    wire [14:0]  a;
    wire [3:0]   read_latency;
    wire [63:0]  read_shift;
    wire [1:0]   dqs_move;
    wire         dqs_load_n;
    wire         chk_wr_valid, chk_rd_ready;
    wire [127:0] chk_wr_data;

    // the calibration's until it is done, then the design's
    assign fifo_wr_valid = calibrated ? wr_valid : chk_wr_valid;
    assign fifo_wr_data = calibrated ? wr_data : chk_wr_data;
    assign fifo_rd_ready = calibrated ? rd_ready : chk_rd_ready;
    assign wr_ready = calibrated && fifo_wr_ready;
    assign rd_valid = calibrated && fifo_rd_valid;
    assign empty = calibrated && used == 0 && !fifo_rd_valid;

    ddr3_fifo #(.RTT_NOM(RTT_NOM)) fifo (
        .clk(clk), .rst(rst), .ready(started),
        .wr_valid(fifo_wr_valid), .wr_data(fifo_wr_data), .wr_ready(fifo_wr_ready),
        .rd_data(rd_data), .rd_valid(fifo_rd_valid), .rd_ready(fifo_rd_ready), .used(used),
        .mem_reset_n(reset_n), .mem_cke(cke), .mem_cs_n(cs_n), .mem_ras_n(ras_n),
        .mem_cas_n(cas_n), .mem_we_n(we_n), .mem_ba(ba), .mem_a(a), .mem_wrdata(wrdata),
        .mem_rdvalid(rdvalid), .mem_rddata(rddata)
    );

    ddr3_phy phy (
        .clk(clk), .clk_io(clk_io), .clk_io_a(clk_io_a), .rst(io_rst),
        .reset_n(reset_n), .cke(cke), .cs_n(cs_n), .ras_n(ras_n), .cas_n(cas_n), .we_n(we_n),
        .ba(ba), .a(a), .wrdata(wrdata), .rdvalid(rdvalid), .rddata(rddata),
        .read_shift(read_shift), .read_latency(read_latency), .delay_move(16'd0),
        .delay_up(1'b1), .delay_load_n(1'b1), .dqs_move(dqs_move), .dqs_load_n(dqs_load_n),
        .ddr_ck_p(ddr_ck_p), .ddr_ck_n(ddr_ck_n), .ddr_cke(ddr_cke), .ddr_reset_n(ddr_reset_n),
        .ddr_cs_n(ddr_cs_n), .ddr_ras_n(ddr_ras_n), .ddr_cas_n(ddr_cas_n), .ddr_we_n(ddr_we_n),
        .ddr_odt(ddr_odt), .ddr_ba(ddr_ba), .ddr_a(ddr_a), .ddr_dm(ddr_dm),
        .ddr_dqs_p(ddr_dqs_p), .ddr_dqs_n(ddr_dqs_n), .ddr_dq(ddr_dq)
    );

    memory_check #(.HAND_OVER(1)) check (
        .clk(clk), .started(started),
        .wr_valid(chk_wr_valid), .wr_data(chk_wr_data), .wr_ready(fifo_wr_ready),
        .rd_data(rd_data), .rd_valid(fifo_rd_valid), .rd_ready(chk_rd_ready), .used(used),
        .read_shift(read_shift), .read_latency(read_latency), .calibrated(calibrated),
        .dqs_move(dqs_move), .dqs_load_n(dqs_load_n), .report()
    );

endmodule

`default_nettype wire
