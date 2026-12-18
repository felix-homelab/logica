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
    parameter SAMPLE_PLL = 1,   // 1: sample on 100 MHz from the PLL; 0: on the oscillator
    parameter DIVIDE = 100,     // a sample every DIVIDE clocks of the sampling clock: 1 MS/s
    parameter MCU_CLOCK = 1,    // 1: the link on the MCU's clock; 0: on the oscillator
    parameter HALF = 0,         // 0: the link at its clock's own rate (120 MHz); 1: at half of it
    parameter TICK_BITS = 25,   // the light: red lasts 2^TICK_BITS clocks of the sampling clock
    parameter PROBE = 0,        // 1: the design's state on the data lines between frames
    parameter FLUSH_BITS = 17   // a block goes out at the latest after 2^FLUSH_BITS clocks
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

    wire        clk;
    wire        clk_ready;
    wire        tick;
    wire [63:0] index;

    sample_clock #(.PLL(SAMPLE_PLL)) clocks (.clk_50m(clk_50m), .clk(clk), .ready(clk_ready));
    wire [31:0] pattern = index[10] ? index[31:0] : {index[31:10], 10'd0};

    stream_core #(
        .DIVIDE(DIVIDE),
        .MCU_CLOCK(MCU_CLOCK),
        .HALF(HALF),
        .IO_REGISTERS(SAMPLE_PLL),  // the simulator has neither the PLL nor the I/O's registers
        .TICK_BITS(TICK_BITS),
        .PROBE(PROBE),
        .SETTINGS(MCU_CLOCK),
        .FLUSH_BITS(FLUSH_BITS)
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
        .sample(pattern),
        .tick(tick),
        .index(index),
        .setting(),
        .setting_given(),
        .mem_wr_valid(),
        .mem_wr_data(),
        .mem_wr_ready(1'b0),
        .mem_rd_valid(1'b0),
        .mem_rd_data(128'd0),
        .mem_rd_ready(),
        .mem_empty(1'b1),
        .mem_ok(1'b0)
    );

    assign pwm_out = 4'b0000;

endmodule

`default_nettype wire
