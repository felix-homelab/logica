// SPDX-License-Identifier: Apache-2.0
//
// The 32 inputs at 1 GS/s: the first pin of each input (devices/fnirsi-dla/docs/pinout.md,
// "The inputs (measured)") as 3.3 V CMOS, through an I/O delay into a deserialiser in IDES8,
// which takes the pin on both edges of the 500 MHz I/O clock and hands 8 bits on the 125 MHz
// word clock: 8 sample times of 1 ns. `times[8*i + t]` is input i at sample time t of the
// clock, t = 0 the earliest (the first bit taken comes out at DO[0], gateware/memory/
// PROVENANCE.md), registered once on the word clock.
//
// Inputs 0 to 6, 8 and 16 to 23 are in bank R1, the others in R2 (devices/fnirsi-dla/docs/
// fpga-design.md); each bank's deserialisers take the I/O clock of its own buffer
// (rtl/fast_clocks.v). The delay is DELAY steps for every input and does not move yet: the
// skew between inputs is to be measured on the bench by sweeping it (issue #208).

`default_nettype none

module fast_inputs #(
    parameter DELAY = 0,                    // the I/O delay, in steps of 25 ps (0 to 127)
    parameter [31:0] IN_R1 = 32'h00FF_017F  // the inputs in bank R1: 0 to 6, 8, 16 to 23
) (
    input  wire         clk_io_r1,
    input  wire         clk_io_r2,
    input  wire         clk_word,
    input  wire         io_rst,
    input  wire [31:0]  pins,
    output reg  [255:0] times = 256'd0
);

    wire [255:0] taken;
    genvar i;
    generate
        for (i = 0; i < 32; i = i + 1) begin : input_pin
            wire delayed;
            GTP_IODELAY #(.DELAY_STEP(DELAY), .DELAY_DEPTH(7)) delay (
                .DO(delayed), .DELAY_OB(), .DI(pins[i]), .LOAD_N(1'b1), .MOVE(1'b0),
                .DIRECTION(1'b0));
            GTP_ISERDES #(.ISERDES_MODE("IDES8"), .GRS_EN("TRUE"), .LRS_EN("TRUE")) des (
                .DI(delayed), .ICLK(1'b0), .DESCLK(IN_R1[i] ? clk_io_r1 : clk_io_r2),
                .RCLK(clk_word), .WADDR(3'd0), .RADDR(3'd0), .RST(io_rst),
                .DO(taken[8*i +: 8]));
        end
    endgenerate

    always @(posedge clk_word) times <= taken;

endmodule

`default_nettype wire
