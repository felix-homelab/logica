// SPDX-License-Identifier: Apache-2.0
//
// A design for the FPGA of the FNIRSI DLA-16/32 Plus that takes samples at a fixed rate, packs
// them into the blocks of the packed stream (gateware/packer) and sends one block in each frame
// over the link to the MCU, a frame for every credit. It is the capture path without the
// inputs: the samples are a test pattern made here, so that whoever receives the blocks can
// check every sample. README.md says how it is used; stream_core.v is all but the pattern.
//
// Sampling starts with the first credit; that sample has index 0. Sample n is
//     n[10] ? n[31:0] : {n[31:10], 10'd0}
// so that 1,024 samples that change every time follow 1,024 that do not, and the packer
// makes plain blocks and blocks of runs in turn. With frames asked for more slowly than
// blocks fill, samples are dropped and the blocks say so, as they are meant to.
//
// The four PWM outputs are held low (off).

`default_nettype none

module stream_top #(
    parameter DIVIDE = 50,      // a sample every DIVIDE clocks of 50 MHz, 2 or more: 1 MS/s
    parameter MCU_CLOCK = 1,    // 1: the link on the MCU's clock; 0: on the oscillator
    parameter HALF = 1,         // half a period of the link's clock, in clocks of its clock
    parameter TICK_BITS = 24,   // the light: red lasts 2^TICK_BITS clocks of 50 MHz
    parameter PROBE = 0,        // 1: the design's state on the data lines between frames
    parameter FLUSH_BITS = 16   // a block goes out at the latest after 2^FLUSH_BITS clocks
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

    wire        tick;
    wire [63:0] index;
    wire [31:0] pattern = index[10] ? index[31:0] : {index[31:10], 10'd0};

    stream_core #(
        .DIVIDE(DIVIDE),
        .MCU_CLOCK(MCU_CLOCK),
        .HALF(HALF),
        .TICK_BITS(TICK_BITS),
        .PROBE(PROBE),
        .SETTINGS(MCU_CLOCK),
        .FLUSH_BITS(FLUSH_BITS)
    ) core (
        .clk_50m(clk_50m),
        .from_mcu(from_mcu),
        .to_mcu(to_mcu),
        .mcu_data(mcu_data),
        .led_red_n(led_red_n),
        .led_green_n(led_green_n),
        .led_blue_n(led_blue_n),
        .sample(pattern),
        .tick(tick),
        .index(index),
        .setting(),
        .setting_given()
    );

    assign pwm_out = 4'b0000;

endmodule

`default_nettype wire
