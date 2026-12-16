// SPDX-License-Identifier: Apache-2.0
//
// A design for the FPGA of the FNIRSI DLA-16/32 Plus that sends frames to the MCU over the
// link between the two, the first use of that link by a design of ours. For every change of
// the MCU's credit line it sends one frame of WORDS words that the MCU can check: word i of
// frame n is {n, i}, 16 bits each, and the frame's 26 free header bits hold n. README.md says
// how it is used.
//
// The clock of the link is made here, 25 MHz from the board's 50 MHz oscillator, and has
// nothing to do with the clock the MCU sends: whether the MCU's block takes frames on such a
// clock is one of the things this design is there to find out. It never takes a frame: its
// ready stays low, and the data lines are driven only while a frame's words go out.
//
// The light: blue, on and off about every 0.7 s, shows that the design is loaded; green for
// about 0.3 s after a frame went out. The four PWM outputs are held low (off).

`default_nettype none

module send_top #(
    parameter WORDS = 256,      // payload words in a frame, 1 to 1024
    parameter HALF = 1,         // half a period of the link's clock, in clocks of 50 MHz
    parameter TICK_BITS = 24    // green lasts 2^TICK_BITS clocks; blue turns every 2^(TICK_BITS+1)
) (
    input  wire        clk_50m,

    // What the MCU sends: its clock, request and valid (not used here), its ready for our
    // frames, and the credit line.
    input  wire [4:0]  from_mcu,
    // What we send: the clock, the request, valid, and our ready for the MCU's frames.
    output wire [3:0]  to_mcu,
    inout  wire [31:0] mcu_data,

    output wire        led_red_n,
    output wire        led_green_n,
    output wire        led_blue_n,

    output wire [3:0]  pwm_out
);

    wire mcu_ready = from_mcu[3];
    wire credit_pin = from_mcu[4];

    // The credit line has no clock in common with us. Its level when the design starts is
    // not a credit: the first two clocks only learn it.
    reg       credit_met = 1'b0;
    reg       credit_now = 1'b0;
    reg       credit_before = 1'b0;
    reg [1:0] settled = 2'd0;
    wire      credit = (settled == 2'd3) && (credit_now != credit_before);

    reg [7:0]  owed = 8'd0;        // frames asked for and not yet started
    reg [15:0] frame = 16'd0;      // the number of the frame, counted from the load

    wire        idle;
    wire        sent;
    wire [9:0]  index;
    // Not in the clock in which `sent` is high: the frame's count goes up in that one.
    wire        start = idle && !sent && owed != 8'd0;
    wire [9:0]  last = WORDS - 1;
    wire        link_clock;
    wire        link_request;
    wire        link_valid;
    wire        link_drive;
    wire [31:0] link_data;

    hspi_sender #(
        .HALF(HALF)
    ) sender (
        .clk(clk_50m),
        .zero(1'b0),
        .yield(1'b0),
        .withdrawn(),
        .start(start),
        .user({10'd0, frame}),
        .last(last),
        .idle(idle),
        .index(index),
        .word({frame, 6'd0, index}),
        .sent(sent),
        .link_clock(link_clock),
        .link_request(link_request),
        .link_valid(link_valid),
        .link_data(link_data),
        .link_drive(link_drive),
        .link_ready(mcu_ready)
    );

    reg [TICK_BITS:0]   counter = {(TICK_BITS + 1) {1'b0}};
    reg [TICK_BITS-1:0] green_left = {TICK_BITS{1'b0}};

    always @(posedge clk_50m) begin
        credit_met <= credit_pin;
        credit_now <= credit_met;
        credit_before <= credit_now;
        if (settled != 2'd3) settled <= settled + 2'd1;

        // A credit while 255 frames are owed is lost; the MCU gives them one at a time.
        if (credit && !start) begin
            if (owed != 8'hFF) owed <= owed + 8'd1;
        end else if (start && !credit) begin
            owed <= owed - 8'd1;
        end

        if (sent) frame <= frame + 16'd1;

        counter <= counter + 1'b1;
        if (sent) green_left <= {TICK_BITS{1'b1}};
        else if (green_left != {TICK_BITS{1'b0}}) green_left <= green_left - 1'b1;
    end

    wire green = green_left != {TICK_BITS{1'b0}};

    assign to_mcu = {1'b0, link_valid, link_request, link_clock};
    assign mcu_data = link_drive ? link_data : 32'bz;

    assign led_red_n   = 1'b1;
    assign led_green_n = !green;
    assign led_blue_n  = !(counter[TICK_BITS] && !green);

    assign pwm_out = 4'b0000;

endmodule

`default_nettype wire
