// SPDX-License-Identifier: Apache-2.0
//
// A design for the FPGA of the FNIRSI DLA-16/32 Plus that tells the MCU what it sees on the
// lines between the two. It is for finding out which MCU pin reaches which FPGA pin without
// the bench's JTAG reader: the MCU sets one line at a time and reads back, over the four
// lines the FPGA sends in every design, which of the FPGA's pins saw it. README.md says how
// it is used.
//
// The other 37 lines of the MCU link are inputs here. Their levels are sent again and again
// as a frame of 48 bits, slowly enough for a computer that asks the MCU for its pins' levels
// over USB:
//
//   to_mcu[0]  changes at every bit (it is the lowest bit of the bit's number)
//   to_mcu[1]  high during bit 0 of a frame
//   to_mcu[2]  the bit
//   to_mcu[3]  the bit, inverted
//
// Bits 0 to 31 are mcu_data[0] to mcu_data[31] and bits 32 to 36 are from_mcu[0] to
// from_mcu[4], all as they were when the frame began. Bits 37 to 47 are the fixed MARK,
// lowest bit first, by which the reader knows that it has a whole frame the right way up.
//
// The light blinks blue, on for the first half of every frame. The four PWM outputs are
// held low (off). Everything else is left alone.

`default_nettype none

module tell_top #(
    // A bit lasts 2^BIT_BITS clocks: 10.5 ms at 50 MHz, so a frame takes 0.5 s.
    parameter BIT_BITS = 19
) (
    input  wire        clk_50m,

    // The five lines the MCU sends besides data, and the 32 data lines: inputs here.
    input  wire [4:0]  from_mcu,
    input  wire [31:0] mcu_data,

    // The four lines the FPGA sends in every design.
    output wire [3:0]  to_mcu,

    // The three colours of the light. A colour is on while its pin is low.
    output wire        led_red_n,
    output wire        led_green_n,
    output wire        led_blue_n,

    // The PWM outputs P0 to P3. Held low: off.
    output wire [3:0]  pwm_out
);

    localparam FRAME = 48;
    localparam [10:0] MARK = 11'h4D3;

    wire [36:0] lines = {from_mcu, mcu_data};

    // The lines have no clock in common with this design: two registers before they are used.
    reg [36:0] lines_met = 37'd0;
    reg [36:0] lines_now = 37'd0;

    // Loading the FPGA sets every register to its initial value, so no reset is needed. The
    // first frame is sent from the initial zeros and is wrong; every later one is right.
    reg [BIT_BITS-1:0] ticks = {BIT_BITS{1'b0}};
    reg [5:0]          number = 6'd0;        // the bit being sent
    reg [FRAME-1:0]    frame = {MARK, 37'd0};
    reg [3:0]          sent = 4'b1010;       // bit 0 of that first frame: a 0, its mark, an even number

    wire bit_ends = &ticks;
    wire [5:0] number_next = (number == FRAME - 1) ? 6'd0 : number + 6'd1;
    wire [FRAME-1:0] frame_next = (number == FRAME - 1) ? {MARK, lines_now} : frame;
    wire bit_next = frame_next[number_next];

    always @(posedge clk_50m) begin
        lines_met <= lines;
        lines_now <= lines_met;

        ticks <= ticks + 1'b1;
        if (bit_ends) begin
            number <= number_next;
            frame <= frame_next;
            // All four change in the same clock, so a reader never sees a bit of one frame
            // beside the number of another for longer than the pins differ in delay.
            sent <= {!bit_next, bit_next, number_next == 6'd0, number_next[0]};
        end
    end

    assign to_mcu = sent;

    assign led_red_n   = 1'b1;
    assign led_green_n = 1'b1;
    assign led_blue_n  = !(number < FRAME / 2);

    assign pwm_out = 4'b0000;

endmodule

`default_nettype wire
