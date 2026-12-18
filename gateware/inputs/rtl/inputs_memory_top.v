// SPDX-License-Identifier: Apache-2.0
//
// The inputs design (rtl/inputs_top.v) with every block through the board's DDR3
// (gateware/memory/README.md, "Blocks through the memory", and past it while it is empty,
// "The way past the memory"): the same inputs, threshold, test
// outputs and start's word for the top (rtl/inputs_sampler.v), sampled on the memory's 100 MHz
// logic clock instead of the PLL's of sample_clock.v, and the stream core with MEMORY = 1, so
// that the 512 MB of the memory take up what the link cannot carry at once. Until the memory
// has calibrated its reads, a few milliseconds after the design is loaded, and if it never
// does, every block goes past it, as in the design without the memory. Until its clocks run
// the core takes no samples.

`default_nettype none

module inputs_memory_top #(
    parameter DIVIDE = 20,          // a sample every DIVIDE clocks of the sampling clock
    parameter SWEEP = 0,
    parameter DUTY = 384,
    parameter SIGN = 0,
    parameter STEP_BITS = 23,
    parameter TEST_OUTPUTS = 0,
    parameter HALF = 1,
    parameter TICK_BITS = 25,
    parameter PROBE = 0,
    parameter BYPASS = 1,           // a block goes past the memory while it is empty
    parameter USE_MEMORY = 1        // 0: the core is never given the memory
) (
    input  wire        clk_50m,
    input  wire [4:0]  from_mcu,
    output wire [3:0]  to_mcu,
    inout  wire [31:0] mcu_data,
    output wire        led_red_n,
    output wire        led_green_n,
    output wire        led_blue_n,
    output wire [3:0]  pwm_out,
    output wire        threshold_level,
    output wire        threshold_sign,
    input  wire [31:0] input_a,
    input  wire [31:0] input_b,

    output wire        ddr_ck_p,
    output wire        ddr_ck_n,
    output wire        ddr_cke,
    output wire        ddr_reset_n,
    output wire        ddr_cs_n,
    output wire        ddr_ras_n,
    output wire        ddr_cas_n,
    output wire        ddr_we_n,
    output wire        ddr_odt,
    output wire [2:0]  ddr_ba,
    output wire [14:0] ddr_a,
    output wire [1:0]  ddr_dm,
    inout  wire [1:0]  ddr_dqs_p,
    inout  wire [1:0]  ddr_dqs_n,
    inout  wire [15:0] ddr_dq
);

    wire         clk, ready, calibrated;
    wire         wr_valid, wr_ready, rd_valid, rd_ready, empty;
    wire [127:0] wr_data, rd_data;

    memory_buffer memory (
        .clk_50m(clk_50m), .clk(clk), .ready(ready), .calibrated(calibrated),
        .wr_valid(wr_valid), .wr_data(wr_data), .wr_ready(wr_ready),
        .rd_valid(rd_valid), .rd_data(rd_data), .rd_ready(rd_ready), .empty(empty),
        .ddr_ck_p(ddr_ck_p), .ddr_ck_n(ddr_ck_n), .ddr_cke(ddr_cke), .ddr_reset_n(ddr_reset_n),
        .ddr_cs_n(ddr_cs_n), .ddr_ras_n(ddr_ras_n), .ddr_cas_n(ddr_cas_n), .ddr_we_n(ddr_we_n),
        .ddr_odt(ddr_odt), .ddr_ba(ddr_ba), .ddr_a(ddr_a), .ddr_dm(ddr_dm),
        .ddr_dqs_p(ddr_dqs_p), .ddr_dqs_n(ddr_dqs_n), .ddr_dq(ddr_dq)
    );

    wire [31:0] setting;
    wire        setting_given;
    wire [31:0] sample;
    wire        tick;
    wire [63:0] index;

    inputs_sampler #(
        .MHZ(100),
        .SWEEP(SWEEP),
        .DUTY(DUTY),
        .SIGN(SIGN),
        .STEP_BITS(STEP_BITS),
        .TEST_OUTPUTS(TEST_OUTPUTS)
    ) sampler (
        .clk(clk),
        .setting(setting),
        .setting_given(setting_given),
        .input_a(input_a),
        .input_b(input_b),
        .sample(sample),
        .pwm_out(pwm_out),
        .threshold_level(threshold_level),
        .threshold_sign(threshold_sign)
    );

    stream_core #(
        .DIVIDE(DIVIDE),
        .MCU_CLOCK(1),
        .HALF(HALF),
        .TICK_BITS(TICK_BITS),
        .PROBE(PROBE),
        .SETTINGS(1),
        .MEMORY(1)
    ) core (
        .clk_50m(clk_50m),
        .clk_sample(clk),
        .clk_sample_ready(ready),
        .from_mcu(from_mcu),
        .to_mcu(to_mcu),
        .mcu_data(mcu_data),
        .led_red_n(led_red_n),
        .led_green_n(led_green_n),
        .led_blue_n(led_blue_n),
        .sample(sample),
        .tick(tick),
        .index(index),
        .setting(setting),
        .setting_given(setting_given),
        .mem_wr_valid(wr_valid),
        .mem_wr_data(wr_data),
        .mem_wr_ready(wr_ready),
        .mem_rd_valid(rd_valid),
        .mem_rd_data(rd_data),
        .mem_rd_ready(rd_ready),
        .mem_empty(empty),
        .mem_ok(calibrated && USE_MEMORY != 0)
    );

endmodule

`default_nettype wire
