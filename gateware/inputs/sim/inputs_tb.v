// SPDX-License-Identifier: Apache-2.0
//
// Checks what the inputs design adds to the stream design's core (which gateware/stream/sim
// checks): that each sample is what was on the inputs two clocks before it, in sweep mode with
// the threshold's setting in it; that the threshold's PWM has the duty the setting says; and
// that the test outputs toggle every 25, 50, 100 and 200 clocks. The link is not run: no credit
// is given, and the core is started by hand. With GIVEN = 1 the core is also handed SETTING, as
// a start from the MCU would (the core's own check covers how it gets there), and the duty, the
// sign, the outputs and sweeping must follow it instead of the parameters. Run by check.sh;
// says PASS or FAIL.

`timescale 1ns / 1ps
`default_nettype none

module inputs_tb;
    parameter SWEEP = 1;
    parameter GIVEN = 0;
    parameter [31:0] SETTING = 32'd0;
    localparam SWEEPING = GIVEN != 0 ? SETTING[13] : SWEEP != 0;
    localparam [10:0] FIXED_DUTY = GIVEN != 0 ? SETTING[10:0] : 11'd700;
    localparam FIXED_SIGN = GIVEN != 0 ? SETTING[11] : 1'b1;
    localparam OUTPUTS = GIVEN != 0 ? SETTING[12] : 1'b1;

    reg clk = 1'b0;
    always #10 clk = ~clk;

    reg  [31:0] input_a = 32'd0;
    reg  [31:0] input_b = 32'd0;
    wire [3:0]  pwm_out;
    wire        threshold_level;
    wire        threshold_sign;
    wire [31:0] mcu_data;
    wire [3:0]  to_mcu;

    inputs_top #(
        .DIVIDE(3),
        .SAMPLE_PLL(0),
        .SWEEP(SWEEP),
        .DUTY(700),
        .SIGN(1),
        .TEST_OUTPUTS(1),
        .STEP_BITS(13),
        .TICK_BITS(8)
    ) dut (
        .clk_50m(clk),
        .from_mcu(5'b00000),
        .to_mcu(to_mcu),
        .mcu_data(mcu_data),
        .led_red_n(),
        .led_green_n(),
        .led_blue_n(),
        .pwm_out(pwm_out),
        .threshold_level(threshold_level),
        .threshold_sign(threshold_sign),
        .input_a(input_a),
        .input_b(input_b)
    );

    // The inputs change at every clock, a little after its edge, and are remembered.
    reg [31:0] a_seen [0:3];
    reg [31:0] b_seen [0:3];
    integer n;
    always @(posedge clk) begin
        for (n = 3; n > 0; n = n - 1) begin
            a_seen[n] <= a_seen[n - 1];
            b_seen[n] <= b_seen[n - 1];
        end
        a_seen[0] <= input_a;
        b_seen[0] <= input_b;
        #2;
        input_a <= $random;
        input_b <= $random;
    end

    integer failed = 0;
    integer samples = 0;
    integer clocks = 0;
    integer high = 0;
    integer last_change [0:3];
    reg [3:0] outs_before = 4'd0;
    reg [31:0] expected;
    reg [10:0] duty;

    initial begin
        for (n = 0; n < 4; n = n + 1) last_change[n] = -1;
    end

    always @(posedge clk) begin
        clocks <= clocks + 1;
        // the sample taken in this clock against the inputs two clocks before
        if (dut.tick && clocks > 8) begin
            samples <= samples + 1;
            duty = SWEEPING ? {dut.sampler.step[4:0], 6'b100000} : FIXED_DUTY;
            if (SWEEPING)
                expected = {4'd0, dut.sampler.step[5], duty, a_seen[1][11:4], b_seen[1][3:0], a_seen[1][3:0]};
            else
                expected = a_seen[1];
            if (dut.sample !== expected) begin
                if (failed < 4) $display("FAIL: sample %0d is %h, the inputs said %h", samples, dut.sample, expected);
                failed = failed + 1;
            end
        end
        // the threshold: high for `duty` clocks of every 2,048
        if (dut.sampler.pwm_count == 11'd0) begin
            duty = SWEEPING ? {dut.sampler.step[4:0], 6'b100000} : FIXED_DUTY;
            if (clocks > 2100 && high != duty && dut.sampler.step_left > 2100) begin
                if (failed < 4) $display("FAIL: the threshold was high %0d clocks of 2048, not %0d", high, duty);
                failed = failed + 1;
            end
            high = 0;
        end
        if (threshold_level) high = high + 1;
        if (threshold_sign !== (SWEEPING ? dut.sampler.step[5] : FIXED_SIGN)) begin
            if (failed < 4) $display("FAIL: the threshold's sign is %b", threshold_sign);
            failed = failed + 1;
        end
        // the test outputs
        if (!OUTPUTS && pwm_out !== 4'b0000) begin
            if (failed < 4) $display("FAIL: a test output is driven although the setting says off");
            failed = failed + 1;
        end
        for (n = 0; n < 4; n = n + 1) begin
            if (pwm_out[n] !== outs_before[n]) begin
                if (last_change[n] >= 0 && clocks - last_change[n] != (25 << n)) begin
                    if (failed < 4) $display("FAIL: output %0d changed after %0d clocks", n, clocks - last_change[n]);
                    failed = failed + 1;
                end
                last_change[n] = clocks;
            end
        end
        outs_before <= pwm_out;
    end

    initial begin
        // started by hand, as the first credit would
        if (GIVEN != 0) begin
            force dut.core.setting = SETTING;
            force dut.core.setting_given = 1'b1;
        end
        #400 force dut.core.running = 1'b1;
        #(2 * 64 * 8192 * 20);
        if (to_mcu[2:1] != 2'b00) begin
            $display("FAIL: a frame was started without a credit");
            failed = failed + 1;
        end
        if (failed == 0 && samples > 1000) $display("PASS: %0d samples, the threshold and the outputs as they should be", samples);
        else if (failed == 0) $display("FAIL: only %0d samples", samples);
        $finish;
    end
endmodule

`default_nettype wire
