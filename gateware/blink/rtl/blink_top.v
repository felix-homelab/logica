// SPDX-License-Identifier: Apache-2.0
//
// The first design of our own for the FPGA of the FNIRSI DLA-16/32 Plus: it steps the light
// through red, green, blue and off, about a third of a second each. It is there to prove the
// way from source to a running FPGA (the tools, the oscillator pin, the light's pins, loading
// over JTAG), not to do anything useful. README.md says what it drives and why.
//
// It drives only pins that FNIRSI's design was seen to drive on the board, and holds every
// one of them but the light at its resting level: the four PWM outputs low (off) and the
// four lines to the MCU low. Everything else, the memory and the inputs included, is left
// alone.

`default_nettype none

module blink_top #(
    // The light takes its next step every 2^STEP_BITS clocks: 0.34 s at 50 MHz.
    parameter STEP_BITS = 24
) (
    input  wire       clk_50m,

    // The three colours of the light. A colour is on while its pin is low.
    output wire       led_red_n,
    output wire       led_green_n,
    output wire       led_blue_n,

    // The PWM outputs P0 to P3. Held low: off.
    output wire [3:0] pwm_out,

    // What the FPGA sends to the MCU besides data. Held low: nothing to say.
    output wire       hspi_clk_out,
    output wire       hspi_request_out,
    output wire       hspi_valid_out,
    output wire       hspi_ready_out
);

    // Loading the FPGA sets every register to its initial value, so no reset is needed.
    reg [STEP_BITS+1:0] counter = {(STEP_BITS + 2) {1'b0}};

    always @(posedge clk_50m) begin
        counter <= counter + 1'b1;
    end

    // The two top bits count the steps: red, green, blue, off.
    wire [1:0] step = counter[STEP_BITS+1:STEP_BITS];

    assign led_red_n   = (step != 2'd0);
    assign led_green_n = (step != 2'd1);
    assign led_blue_n  = (step != 2'd2);

    assign pwm_out          = 4'b0000;
    assign hspi_clk_out     = 1'b0;
    assign hspi_request_out = 1'b0;
    assign hspi_valid_out   = 1'b0;
    assign hspi_ready_out   = 1'b0;

endmodule

`default_nettype wire
