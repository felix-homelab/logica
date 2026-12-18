// SPDX-License-Identifier: Apache-2.0
//
// For the simulator only: the stream design (gateware/stream/rtl/stream_top.v) with every
// block through the memory's FIFO, as memory_top.v builds it with CHECK = 3, but with the
// FIFO's controller on our model of the memory in place of the PHY and the pins, and the
// memory's start shortened. Same parameters and ports as stream_top, so that the stream
// design's testbench runs it unchanged (sim/check.sh: `-DSTREAM_TOP=stream_memory_top`) and
// the reference decoder checks every sample that came through the memory.

`timescale 1ns / 1ps
// Which ways the blocks may go, for the testbench that cannot set this top's parameters:
// 0 every block through the memory, 1 past it while it is empty, 2 the memory never given,
// 3 as 1 with the memory's reads held up again and again for up to 511 clocks, as a memory
// busy with other things would: blocks then find a buffer free while the memory holds words,
// which the plain runs never meet, and must not overtake them.
`ifndef MEMORY_WAYS
`define MEMORY_WAYS 1
`endif
`default_nettype none

module stream_memory_top #(
    parameter SAMPLE_PLL = 0,   // the simulator samples on the oscillator
    parameter DIVIDE = 100,
    parameter MCU_CLOCK = 1,
    parameter HALF = 1,
    parameter TICK_BITS = 25,
    parameter PROBE = 0,
    parameter FLUSH_BITS = 17,
    parameter WORD_BITS = 11,   // the FIFO: 2^11 words, 32 blocks
    parameter BYPASS = `MEMORY_WAYS != 0,       // a block goes past the memory while it is empty
    parameter USE_MEMORY = `MEMORY_WAYS != 2,   // 0: the core is never given the memory
    parameter STALLS = `MEMORY_WAYS == 3        // 1: the reads are held up now and then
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

    // the reads held up: a shift register's bits say when and for how long
    reg  [15:0] chance = 16'hACE1;
    reg  [8:0]  hold = 9'd0;
    wire        stall = STALLS != 0 && hold != 9'd0;
    wire        core_rd_ready;
    assign      rd_ready = core_rd_ready && !stall;
    always @(posedge clk) begin
        chance <= {chance[14:0], chance[15] ^ chance[13] ^ chance[12] ^ chance[10]};
        if (hold != 9'd0) hold <= hold - 9'd1;
        else if (chance[5:0] == 6'd0) hold <= chance[14:6];
    end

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
        .IO_REGISTERS(0),
        .TICK_BITS(TICK_BITS),
        .PROBE(PROBE),
        .SETTINGS(MCU_CLOCK),
        .FLUSH_BITS(FLUSH_BITS),
        .MEMORY(1),
        .BYPASS(BYPASS)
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
        .mem_rd_valid(rd_valid && !stall),
        .mem_rd_data(rd_data),
        .mem_rd_ready(core_rd_ready),
        .mem_empty(used == 0 && !rd_valid),
        .mem_ok(ready && USE_MEMORY != 0)
    );

    assign pwm_out = 4'b0000;

    // Blocks that began on each way since the design was loaded, for the testbench.
    integer straight_blocks = 0;
    integer memory_blocks = 0;
    // blocks that found a buffer free and went into the memory all the same, because it held
    // words: the case the order of the blocks depends on
    integer held_back = 0;
    reg     straight_before = 1'b0;
    reg     offering_before = 1'b0;
    always @(posedge clk) begin
        straight_before <= core.straight;
        offering_before <= core.offering;
        if (core.straight && !straight_before) straight_blocks = straight_blocks + 1;
        if (core.offering && !offering_before) memory_blocks = memory_blocks + 1;
        if (!core.offering && !core.straight && core.staged >= 8'd64 && core.buffer_free
            && core.mem_ok && !core.mem_empty) held_back = held_back + 1;
        if (core.straight && core.offering) begin
            $display("FAIL: a block on both ways at once");
            $finish;
        end
    end

endmodule

`default_nettype wire
