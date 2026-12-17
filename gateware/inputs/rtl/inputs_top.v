// SPDX-License-Identifier: Apache-2.0
//
// A design for the FPGA of the FNIRSI DLA-32 Plus that samples the analyser's inputs and sends
// them to the MCU in the blocks of the packed stream, through the stream design's core
// (gateware/stream/rtl/stream_core.v). For the bench: README.md says how it is used.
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

    // The inputs, through two registers each.
    reg [31:0] a_met = 32'd0;
    reg [31:0] a_now = 32'd0;
    reg [31:0] b_met = 32'd0;
    reg [31:0] b_now = 32'd0;

    // The threshold: an 11-bit PWM, and in a sweep its setting.
    reg [10:0]          pwm_count = 11'd0;
    reg [STEP_BITS-1:0] step_left = {STEP_BITS{1'b0}};
    reg [5:0]           step = 6'd0;
    wire [31:0]         setting;
    wire                setting_given;
    wire                sweeping = setting_given ? setting[13] : (SWEEP != 0);
    wire [10:0]         duty = sweeping ? {step[4:0], 6'b100000}
                             : (setting_given ? setting[10:0] : DUTY[10:0]);
    wire                sign = sweeping ? step[5] : (setting_given ? setting[11] : (SIGN != 0));
    wire                outputs_on = setting_given ? setting[12] : (TEST_OUTPUTS != 0);

    // The test outputs: each toggles after half a microsecond, one, two or four.
    reg [8:0] out_count = 9'd0;
    reg [3:0] outs = 4'd0;

    always @(posedge clk) begin
        a_met <= input_a;
        a_now <= a_met;
        b_met <= input_b;
        b_now <= b_met;

        pwm_count <= pwm_count + 11'd1;
        step_left <= step_left + 1'b1;
        if (step_left == {STEP_BITS{1'b1}}) step <= step + 6'd1;

        out_count <= out_count == 4 * MHZ - 1 ? 9'd0 : out_count + 9'd1;
        if (out_count % (MHZ / 2) == MHZ / 2 - 1) outs[0] <= !outs[0];
        if (out_count % MHZ == MHZ - 1) outs[1] <= !outs[1];
        if (out_count % (2 * MHZ) == 2 * MHZ - 1) outs[2] <= !outs[2];
        if (out_count == 4 * MHZ - 1) outs[3] <= !outs[3];
    end

    wire [31:0] swept = {4'd0, sign, duty, a_now[11:4], b_now[3:0], a_now[3:0]};
    wire [31:0] sample = sweeping ? swept : a_now;
    wire        tick;
    wire [63:0] index;

    stream_core #(
        .DIVIDE(DIVIDE),
        .MCU_CLOCK(MCU_CLOCK),
        .HALF(HALF),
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
        .mem_empty(1'b1)
    );

    assign threshold_level = pwm_count < duty;
    assign threshold_sign = sign;
    assign pwm_out = outputs_on ? outs : 4'b0000;

endmodule

`default_nettype wire
