// SPDX-License-Identifier: Apache-2.0
//
// A design for the FPGA of the FNIRSI DLA-32 Plus that samples the analyser's inputs and sends
// them to the MCU in the blocks of the packed stream, through the stream design's core
// (gateware/stream/rtl/stream_core.v). For the bench: README.md says how it is used. What it
// samples and puts out is in rtl/inputs_sampler.v, which inputs_memory_top shares.
//
// Each input reaches two pins of the FPGA (devices/fnirsi-dla/docs/pinout.md, "The inputs
// (measured)"); `input_a` is the first pin of each pair as that table lists it, `input_b` the
// second. Both are read as 3.3 V CMOS and go through two registers on the sampling clock
// (100 MHz from the PLL, gateware/stream/rtl/sample_clock.v) before they are sampled.
//
// The input threshold is a PWM on `threshold_level`, filtered on the board, with its sign on
// `threshold_sign`; which duty gives which threshold is not known yet. With SWEEP = 1 the
// design steps the threshold through 64 settings, each held for about 84 ms, and puts the setting into every sample, so that the host can tell from the
// samples alone at which settings the inputs follow what drives them:
//     [3:0]   inputs 0 to 3, first pin       [15:8]  inputs 4 to 11, first pin
//     [7:4]   inputs 0 to 3, second pin      [26:16] the duty, of 2,048   [27] the sign
// With SWEEP = 0 the threshold is DUTY and SIGN, and the samples are inputs 0 to 31, first pin.
//
// With TEST_OUTPUTS = 1 the four PWM outputs carry square waves of 1 MHz, 500 kHz, 250 kHz
// and 125 kHz, for the bench where they are wired to inputs 0 to 3; with 0 they are held low.
//
// The parameters hold until the MCU sends a start (stream_core.v); then its word for the top
// decides, and the parameters no longer count:
//     [10:0] the threshold's duty, of 2,048     [11] its sign
//     [12]   the test outputs on                [13] sweep (the duty and sign above unused)
// The rate comes with the start as well. So one build serves every setting, and the outputs
// stay low unless the start says otherwise.

`default_nettype none

module inputs_top #(
    parameter SAMPLE_PLL = 1,       // 1: sample on 100 MHz from the PLL; 0: on the oscillator
    parameter DIVIDE = 20,          // a sample every DIVIDE clocks of the sampling clock
    parameter SWEEP = 0,
    parameter DUTY = 384,           // the threshold's PWM, of 2,048, when not sweeping: right
    parameter SIGN = 0,             // for 3.3 V logic (README.md)
    parameter STEP_BITS = 23,       // a sweep's setting lasts 2^STEP_BITS clocks
    parameter TEST_OUTPUTS = 0,
    parameter MCU_CLOCK = 1,
    parameter HALF = 1,
    parameter TICK_BITS = 25,
    parameter PROBE = 0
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
    input  wire [31:0] input_b
);

    // The test outputs' periods and the PWM are counted in clocks of the sampling clock.
    localparam MHZ = SAMPLE_PLL != 0 ? 100 : 50;
    wire clk;
    wire clk_ready;
    sample_clock #(.PLL(SAMPLE_PLL)) clocks (.clk_50m(clk_50m), .clk(clk), .ready(clk_ready));

    wire [31:0] setting;
    wire        setting_given;
    wire [31:0] sample;
    wire        tick;
    wire [63:0] index;

    inputs_sampler #(
        .MHZ(MHZ),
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
        .MCU_CLOCK(MCU_CLOCK),
        .HALF(HALF),
        .IO_REGISTERS(SAMPLE_PLL),  // the simulator has neither the PLL nor the I/O's registers
        .TICK_BITS(TICK_BITS),
        .PROBE(PROBE),
        .SETTINGS(MCU_CLOCK)
    ) core (
        .clk_50m(clk_50m),
        .clk_sample(clk),
        .clk_sample_ready(clk_ready),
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
        .mem_wr_valid(),
        .mem_wr_data(),
        .mem_wr_ready(1'b0),
        .mem_rd_valid(1'b0),
        .mem_rd_data(128'd0),
        .mem_rd_ready(),
        .mem_empty(1'b1),
        .mem_ok(1'b0)
    );

endmodule

`default_nettype wire
