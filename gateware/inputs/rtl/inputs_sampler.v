// SPDX-License-Identifier: Apache-2.0
//
// What the inputs designs sample and put out, on the sampling clock: the 32 inputs through two
// registers each, the threshold's PWM and sign, and the four test outputs (rtl/inputs_top.v
// says what each does and which bits of the start's word for the top choose them). Shared by
// inputs_top, which samples on the PLL's 100 MHz, and inputs_memory_top, which samples on the
// memory's logic clock and buffers the blocks in the DDR3.

`default_nettype none

module inputs_sampler #(
    parameter MHZ = 100,            // the sampling clock, which counts the outputs' periods
    parameter SWEEP = 0,
    parameter DUTY = 384,
    parameter SIGN = 0,
    parameter STEP_BITS = 23,
    parameter TEST_OUTPUTS = 0
) (
    input  wire        clk,
    input  wire [31:0] setting,         // the start's word for the top (stream_core.v)
    input  wire        setting_given,
    input  wire [31:0] input_a,
    input  wire [31:0] input_b,
    output wire [31:0] sample,
    output wire [3:0]  pwm_out,
    output wire        threshold_level,
    output wire        threshold_sign
);

    // The inputs, through two registers each.
    reg [31:0] a_met = 32'd0;
    reg [31:0] a_now = 32'd0;
    reg [31:0] b_met = 32'd0;
    reg [31:0] b_now = 32'd0;

    // The threshold: an 11-bit PWM, and in a sweep its setting.
    reg [10:0]          pwm_count = 11'd0;
    reg [STEP_BITS-1:0] step_left = {STEP_BITS{1'b0}};
    reg [5:0]           step = 6'd0;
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
    assign sample = sweeping ? swept : a_now;

    assign threshold_level = pwm_count < duty;
    assign threshold_sign = sign;
    assign pwm_out = outputs_on ? outs : 4'b0000;

endmodule

`default_nettype wire
