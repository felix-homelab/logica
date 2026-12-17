// SPDX-License-Identifier: Apache-2.0
//
// For the simulator only: the stream design (gateware/stream/rtl/stream_top.v) with every
// block through the memory's FIFO, as memory_top.v builds it with CHECK = 3, but with the
// FIFO's controller on our model of the memory in place of the PHY and the pins, and the
// memory's start shortened. Same parameters and ports as stream_top, so that the stream
// design's testbench runs it unchanged (sim/check.sh: `-DSTREAM_TOP=stream_memory_top`) and
// the reference decoder checks every sample that came through the memory.

`timescale 1ns / 1ps
`default_nettype none

module stream_memory_top #(
    parameter SAMPLE_PLL = 0,   // the simulator samples on the oscillator
    parameter DIVIDE = 100,
    parameter MCU_CLOCK = 1,
    parameter HALF = 1,
    parameter TICK_BITS = 25,
    parameter PROBE = 0,
    parameter FLUSH_BITS = 17,
    parameter WORD_BITS = 11    // the FIFO: 2^11 words, 32 blocks
) (
    input  wire        clk_50m,
    input  wire [4:0]  from_mcu,
    output wire [3:0]  to_mcu,
    inout  wire [31:0] mcu_data,
    output wire        led_red_n,
    output wire        led_green_n,
    output wire        led_blue_n,
    output wire [3:0]  pwm_out
);

    wire        clk = clk_50m;
    // the controller loads its first wait in reset: 16 clocks of it at the start
    reg  [3:0]  boot = 4'd0;
    always @(posedge clk) if (boot != 4'd15) boot <= boot + 4'd1;
    wire [63:0] index;
    wire [31:0] pattern = index[10] ? index[31:0] : {index[31:10], 10'd0};

    wire         ready, wr_valid, wr_ready, rd_valid, rd_ready;
    wire [127:0] wr_data, rd_data;
    wire [WORD_BITS:0] used;
    wire         reset_n, cke, cs_n, ras_n, cas_n, we_n, rdvalid;
    wire [2:0]   ba;
    wire [14:0]  a;
    wire [127:0] wrdata, rddata;

    ddr3_fifo #(.WORD_BITS(WORD_BITS), .RESET_CLOCKS(100), .CKE_CLOCKS(250)) fifo (
        .clk(clk), .rst(boot != 4'd15), .ready(ready),
        .wr_valid(wr_valid), .wr_data(wr_data), .wr_ready(wr_ready),
        .rd_data(rd_data), .rd_valid(rd_valid), .rd_ready(rd_ready), .used(used),
        .mem_reset_n(reset_n), .mem_cke(cke), .mem_cs_n(cs_n), .mem_ras_n(ras_n),
        .mem_cas_n(cas_n), .mem_we_n(we_n), .mem_ba(ba), .mem_a(a), .mem_wrdata(wrdata),
        .mem_rdvalid(rdvalid), .mem_rddata(rddata)
    );

    ddr3_model #(.STORE_BITS(WORD_BITS), .READ_LATENCY(6), .RESET_MIN(400), .CKE_MIN(1000)) memory (
        .clk(clk), .reset_n(reset_n), .cke(cke), .cs_n(cs_n), .ras_n(ras_n), .cas_n(cas_n),
        .we_n(we_n), .ba(ba), .a(a), .wrdata(wrdata), .rdvalid(rdvalid), .rddata(rddata)
    );

    stream_core #(
        .DIVIDE(DIVIDE),
        .MCU_CLOCK(MCU_CLOCK),
        .HALF(HALF),
        .TICK_BITS(TICK_BITS),
        .PROBE(PROBE),
        .SETTINGS(MCU_CLOCK),
        .FLUSH_BITS(FLUSH_BITS),
        .MEMORY(1)
    ) core (
        .clk_50m(clk_50m),
        .clk_sample(clk),
        .clk_sample_ready(1'b1),
        .from_mcu(from_mcu),
        .to_mcu(to_mcu),
        .mcu_data(mcu_data),
        .led_red_n(led_red_n),
        .led_green_n(led_green_n),
        .led_blue_n(led_blue_n),
        .sample(pattern),
        .tick(),
        .index(index),
        .setting(),
        .setting_given(),
        .mem_wr_valid(wr_valid),
        .mem_wr_data(wr_data),
        .mem_wr_ready(wr_ready),
        .mem_rd_valid(rd_valid),
        .mem_rd_data(rd_data),
        .mem_rd_ready(rd_ready),
        .mem_empty(used == 0 && !rd_valid)
    );

    assign pwm_out = 4'b0000;

endmodule

`default_nettype wire
