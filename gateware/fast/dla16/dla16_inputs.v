// SPDX-License-Identifier: Apache-2.0
//
// The DLA-16 Plus's 16 inputs at 1 GS/s, in the place of rtl/fast_inputs.v and under the same module
// name, so that rtl/fast_design.v is the release's to the letter: a build takes one of the two files.
// Inputs 0 to 15 are sampled as there; 16 to 31, which this model does not have, read 0 and take no
// pin.
//
// Inputs 0, 2, 8 and 9 are in bank R1, the others in R2: their pins (constraints.fdc) by the pads
// in devices/fnirsi-dla/docs/pinout.md, "The inputs (measured)".

`default_nettype none

module fast_inputs #(
    parameter DELAY = 0,                    // the I/O delay, in steps of 25 ps (0 to 127)
    parameter [15:0] IN_R1 = 16'h0305       // the inputs in bank R1: 0, 2, 8, 9
) (
    input  wire         clk_io_r1,
    input  wire         clk_io_r2,
    input  wire         clk_word,
    input  wire         io_rst,
    input  wire [31:0]  pins,               // 31:16 are not used
    output wire [255:0] times
);

    wire [127:0] taken;
    reg  [127:0] kept = 128'd0;
    genvar i;
    generate
        for (i = 0; i < 16; i = i + 1) begin : input_pin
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

    always @(posedge clk_word) kept <= taken;
    assign times = {128'd0, kept};

endmodule

`default_nettype wire
