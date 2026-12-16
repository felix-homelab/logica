// SPDX-License-Identifier: Apache-2.0
//
// A design for the FPGA of the FNIRSI DLA-16/32 Plus that receives frames from the MCU over the
// HSPI link and sends each back on the next credit, for the bench: the firmware sends a frame
// of a few words, gives a credit, and the host compares what came back. README.md says how.
//
// The link runs on the MCU's clock, HTCLK (from_mcu[0], 120 MHz while the MCU's block is on):
// the receiver takes the MCU's words where it rises, and the send design's sender makes the
// clock back to the MCU at half of it. The frame sent back has the payload words that came
// (at most 511, kept in a block RAM; the MCU sends at most 256), and in its 26 free bits:
//     [25]    the CRC was right          [24:21] the number in the MCU's header
//     [20:12] the payload words          [11:0]  the low 12 of the MCU's free bits
// A credit while no frame waits is kept until one has come.
//
// The light: blue while loaded, green for a moment after a frame went back, red for a moment
// after a frame came with a wrong CRC. The four PWM outputs are held low.

`default_nettype none

module hear_top #(
    parameter HALF = 1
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

    wire clk = from_mcu[0];
    wire mcu_request = from_mcu[1];
    wire mcu_valid = from_mcu[2];
    wire mcu_ready = from_mcu[3];
    wire credit_pin = from_mcu[4];

    // credits, as in the send design
    reg       credit_met = 1'b0;
    reg       credit_now = 1'b0;
    reg       credit_before = 1'b0;
    reg [1:0] settled = 2'd0;
    wire      credit = (settled == 2'd3) && (credit_now != credit_before);
    reg [7:0] owed = 8'd0;

    wire        idle;
    wire        sent;
    wire [9:0]  index;
    wire        start;
    wire        busy;
    wire        ready;
    wire        put;
    wire [8:0]  put_at;
    wire [31:0] put_word;
    wire        done;
    wire        good;
    wire [3:0]  number;
    wire [25:0] user;
    wire [10:0] words;

    hspi_receiver #(
        .KEEP_BITS(9)
    ) receiver (
        .clk(clk),
        .allow(idle && !start),
        .busy(busy),
        .mcu_request(mcu_request),
        .mcu_valid(mcu_valid),
        .mcu_data(mcu_data),
        .ready(ready),
        .put(put),
        .put_at(put_at),
        .put_word(put_word),
        .done(done),
        .good(good),
        .number(number),
        .user(user),
        .words(words)
    );

    reg [31:0] kept [0:511];
    reg        waiting = 1'b0;          // a frame came and has not gone back
    reg [25:0] back_user = 26'd0;
    reg [9:0]  back_last = 10'd0;
    reg [31:0] word = 32'd0;
    // Not in the clock in which a frame ends: what goes back is taken over in that one.
    assign start = idle && !sent && waiting && owed != 8'd0 && !busy && !done;

    wire        link_clock;
    wire        link_request;
    wire        link_valid;
    wire        link_drive;
    wire [31:0] link_data;

    hspi_sender #(
        .HALF(HALF)
    ) sender (
        .clk(clk),
        .zero(1'b0),
        .yield(1'b0),
        .withdrawn(),
        .start(start),
        .user(back_user),
        .last(back_last),
        .idle(idle),
        .index(index),
        .word(word),
        .sent(sent),
        .link_clock(link_clock),
        .link_request(link_request),
        .link_valid(link_valid),
        .link_data(link_data),
        .link_drive(link_drive),
        .link_ready(mcu_ready)
    );

    reg [7:0] green_left = 8'd0;
    reg [7:0] red_left = 8'd0;
    reg [26:0] counter = 27'd0;

    always @(posedge clk) begin
        credit_met <= credit_pin;
        credit_now <= credit_met;
        credit_before <= credit_now;
        if (settled != 2'd3) settled <= settled + 2'd1;
        if (credit && !start) begin
            if (owed != 8'hFF) owed <= owed + 8'd1;
        end else if (start && !credit) begin
            owed <= owed - 8'd1;
        end

        if (put) kept[put_at] <= put_word;
        word <= kept[index[8:0]];
        if (done) begin
            waiting <= 1'b1;
            back_user <= {good, number, words > 11'd511 ? 9'd511 : words[8:0], user[11:0]};
            back_last <= words == 11'd0 ? 10'd0 : (words > 11'd511 ? 10'd510 : words[9:0] - 10'd1);
        end else if (start) begin
            waiting <= 1'b0;
        end

        counter <= counter + 1'b1;
        if (sent) green_left <= 8'hFF;
        else if (green_left != 8'd0) green_left <= green_left - 8'd1;
        if (done && !good) red_left <= 8'hFF;
        else if (red_left != 8'd0) red_left <= red_left - 8'd1;
    end

    assign to_mcu = {ready, link_valid, link_request, link_clock};
    assign mcu_data = link_drive ? link_data : 32'bz;
    assign led_red_n = red_left == 8'd0;
    assign led_green_n = green_left == 8'd0;
    assign led_blue_n = !(counter[26] && green_left == 8'd0 && red_left == 8'd0);
    assign pwm_out = 4'b0000;

endmodule

`default_nettype wire
