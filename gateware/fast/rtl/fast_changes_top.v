// SPDX-License-Identifier: Apache-2.0
//
// A test build, NEVER TO BE RELEASED (issue #250): the first release's design
// (rtl/fast_release_top.v) whose packer makes blocks of changes in place of blocks of runs
// (CHANGES = 1, gateware/packer/rtl/changes_packer.v) and whose report says so
// (rtl/fast_changes_report.v). Only a Logica that reads such blocks can capture with it.
// README.md ("The test build with blocks of changes") says how it is built and used.

`default_nettype none

module fast_changes_top #(
    parameter TICK_BITS = 25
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

    fast_design #(
        .LANES(8),
        .DIVIDE(4),
        .PATTERN(0),
        .TICK_BITS(TICK_BITS),
        .MEMORY(1),
        .MODES(1),
        .PACKED(1),
        .RELEASE(1),
        .CHANGES(1),
        .TAKES(3'd7)                // the trigger (rtl/fast_trigger.v, rtl/trigger_gate.v), the outputs
                                    // (rtl/fast_outputs.v) and the light (rtl/fast_light.v)
    ) fast (
        .clk_50m(clk_50m),
        .from_mcu(from_mcu),
        .to_mcu(to_mcu),
        .mcu_data(mcu_data),
        .led_red_n(led_red_n),
        .led_green_n(led_green_n),
        .led_blue_n(led_blue_n),
        .pwm_out(pwm_out),
        .threshold_level(threshold_level),
        .threshold_sign(threshold_sign),
        .input_a(input_a),
        .clk_mem(clk),
        .clk_mem_ready(ready),
        .mem_wr_valid(wr_valid),
        .mem_wr_data(wr_data),
        .mem_wr_ready(wr_ready),
        .mem_rd_valid(rd_valid),
        .mem_rd_data(rd_data),
        .mem_rd_ready(rd_ready),
        .mem_empty(empty),
        .mem_ok(calibrated)
    );

endmodule

`default_nettype wire
