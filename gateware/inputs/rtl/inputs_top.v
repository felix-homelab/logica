// SPDX-License-Identifier: Apache-2.0
//
// A design for the FPGA of the FNIRSI DLA-32 Plus that samples the analyser's inputs and sends
// them to the MCU in the blocks of the packed stream, through the stream design's core
// (gateware/stream/rtl/stream_core.v). For the bench: README.md says how it is used.
//
// Each input reaches two pins of the FPGA (devices/fnirsi-dla/docs/pinout.md, "The inputs
// (measured)"); `input_a` is the first pin of each pair as that table lists it, `input_b` the
// second. Both are read as 3.3 V CMOS and go through two registers on the 50 MHz clock
// before they are sampled.
//
// The input threshold is a PWM on `threshold_level`, filtered on the board, with its sign on
// `threshold_sign`; which duty gives which threshold is not known yet. With SWEEP = 1 the
// design steps the threshold through 64 settings, each held for 2^STEP_BITS clocks
// (about 84 ms), and puts the setting into every sample, so that the host can tell from the
// samples alone at which settings the inputs follow what drives them:
//     [3:0]   inputs 0 to 3, first pin       [15:8]  inputs 4 to 11, first pin
//     [7:4]   inputs 0 to 3, second pin      [26:16] the duty, of 2,048   [27] the sign
// With SWEEP = 0 the threshold is DUTY and SIGN, and the samples are inputs 0 to 31, first pin.
//
// With TEST_OUTPUTS = 1 the four PWM outputs carry square waves of 1 MHz, 500 kHz, 250 kHz
// and 125 kHz, for the bench where they are wired to inputs 0 to 3; with 0 they are held low.

`default_nettype none

module inputs_top #(
    parameter DIVIDE = 10,          // a sample every DIVIDE clocks of 50 MHz: 5 MS/s
    parameter SWEEP = 1,
    parameter DUTY = 1024,          // the threshold's PWM, of 2,048, when not sweeping
    parameter SIGN = 1,
    parameter STEP_BITS = 22,       // a sweep's setting lasts 2^STEP_BITS clocks
    parameter TEST_OUTPUTS = 1,
    parameter MCU_CLOCK = 1,
    parameter HALF = 1,
    parameter TICK_BITS = 24,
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

    wire clk = clk_50m;

    // The inputs, through two registers each.
    reg [31:0] a_met = 32'd0;
    reg [31:0] a_now = 32'd0;
    reg [31:0] b_met = 32'd0;
    reg [31:0] b_now = 32'd0;

    // The threshold: an 11-bit PWM, and in a sweep its setting.
    reg [10:0]          pwm_count = 11'd0;
    reg [STEP_BITS-1:0] step_left = {STEP_BITS{1'b0}};
    reg [5:0]           step = 6'd0;
    wire [10:0]         duty = SWEEP != 0 ? {step[4:0], 6'b100000} : DUTY[10:0];
    wire                sign = SWEEP != 0 ? step[5] : (SIGN != 0);

    // The test outputs: each toggles after 25, 50, 100 or 200 clocks.
    reg [7:0] out_count = 8'd0;
    reg [3:0] outs = 4'd0;

    always @(posedge clk) begin
        a_met <= input_a;
        a_now <= a_met;
        b_met <= input_b;
        b_now <= b_met;

        pwm_count <= pwm_count + 11'd1;
        step_left <= step_left + 1'b1;
        if (step_left == {STEP_BITS{1'b1}}) step <= step + 6'd1;

        out_count <= out_count == 8'd199 ? 8'd0 : out_count + 8'd1;
        if (out_count % 25 == 24) outs[0] <= !outs[0];
        if (out_count % 50 == 49) outs[1] <= !outs[1];
        if (out_count % 100 == 99) outs[2] <= !outs[2];
        if (out_count == 8'd199) outs[3] <= !outs[3];
    end

    wire [31:0] swept = {4'd0, sign, duty, a_now[11:4], b_now[3:0], a_now[3:0]};
    wire [31:0] sample = SWEEP != 0 ? swept : a_now;
    wire        tick;
    wire [63:0] index;

    stream_core #(
        .DIVIDE(DIVIDE),
        .MCU_CLOCK(MCU_CLOCK),
        .HALF(HALF),
        .TICK_BITS(TICK_BITS),
        .PROBE(PROBE)
    ) core (
        .clk_50m(clk_50m),
        .from_mcu(from_mcu),
        .to_mcu(to_mcu),
        .mcu_data(mcu_data),
        .led_red_n(led_red_n),
        .led_green_n(led_green_n),
        .led_blue_n(led_blue_n),
        .sample(sample),
        .tick(tick),
        .index(index)
    );

    assign threshold_level = pwm_count < duty;
    assign threshold_sign = sign;
    assign pwm_out = TEST_OUTPUTS != 0 ? outs : 4'b0000;

endmodule

`default_nettype wire
