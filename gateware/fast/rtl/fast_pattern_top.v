// SPDX-License-Identifier: Apache-2.0
//
// The fast design (rtl/fast_design.v) with PATTERN = 1: the samples are the stream design's test pattern in place of the inputs, for the host to check every sample. 8 lanes at
// 250 MS/s (DIVIDE 4), in plain blocks. README.md says how it is built and used.

`default_nettype none

module fast_pattern_top #(
    parameter SIM = 0,          // 1: for the simulator (sim/fast_tb.v)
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
    input  wire [31:0] input_a
);

    fast_design #(
        .LANES(8),
        .DIVIDE(4),
        .PATTERN(1),
        .SIM(SIM),
        .TICK_BITS(TICK_BITS)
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
        .input_a(input_a)
    );

endmodule

`default_nettype wire
