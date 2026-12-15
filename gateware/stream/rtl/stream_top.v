// SPDX-License-Identifier: Apache-2.0
//
// A design for the FPGA of the FNIRSI DLA-16/32 Plus that takes samples at a fixed rate, packs
// them into the blocks of the packed stream (gateware/packer) and sends one block in each frame
// over the link to the MCU, a frame for every credit. It is the capture path without the
// inputs: the samples are a test pattern made here, so that whoever receives the blocks can
// check every sample. README.md says how it is used.
//
// Sampling starts with the first credit; that sample has index 0. Sample n is
//     n[10] ? n[31:0] : {n[31:10], 10'd0}
// so that 1,024 samples that change every time follow 1,024 that do not, and the packer
// makes plain blocks and blocks of runs in turn. A sample that comes while the packer cannot
// take it is dropped and counted, and the packer is told before it takes the next one: the
// blocks then say where samples are missing and how many. With frames asked for more slowly
// than blocks fill, that is what happens, and it is meant to.
//
// The link is that of the send design: 25 MHz from the board's 50 MHz oscillator, the clock
// made here, the data lines driven only while a frame's words go out. The frame's 26 free
// header bits hold the count of frames sent, from 0.
//
// The light: blue, on and off about every 0.7 s, shows that the design is loaded; green for
// about 0.3 s after a frame went out; red for as long after samples were dropped. The four
// PWM outputs are held low (off).

`default_nettype none

module stream_top #(
    parameter DIVIDE = 50,      // a sample every DIVIDE clocks of 50 MHz, 2 or more: 1 MS/s
    parameter HALF = 1,         // half a period of the link's clock, in clocks of 50 MHz
    parameter TICK_BITS = 24,   // the light: as in the send design
    // 1: between frames the data lines show the design's state (`probe` below) instead of
    // being let go, for `dla_fw hspi lines`. The MCU only reads them, so nothing fights.
    parameter PROBE = 0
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

    wire clk = clk_50m;
    // The packer's registers have no values of their own: it is held in reset for the
    // design's first 16 clocks.
    reg [3:0] reset_left = 4'hF;
    wire      rst = reset_left != 4'h0;
    wire mcu_ready = from_mcu[3];
    wire credit_pin = from_mcu[4];

    // ---- credits, as in the send design ----
    reg       credit_met = 1'b0;
    reg       credit_now = 1'b0;
    reg       credit_before = 1'b0;
    reg [1:0] settled = 2'd0;
    wire      credit = (settled == 2'd3) && (credit_now != credit_before);
    reg [7:0] owed = 8'd0;
    reg       running = 1'b0;

    // ---- the samples ----
    reg [15:0] divider = 16'd0;
    wire       tick = running && divider == DIVIDE - 1;
    reg [63:0] next_index = 64'd0;      // the index of the sample that is due
    wire [31:0] pattern = next_index[10] ? next_index[31:0] : {next_index[31:10], 10'd0};
    reg [63:0] missed = 64'd0;          // dropped, and not yet told to the packer

    wire in_ready;
    wire cmd_ready;
    // The packer is told of dropped samples before it takes another; no sample goes with it.
    // Never in a clock in which a sample is due: that sample would be missed too, and with a
    // sample every 2 clocks and the packer ready every other clock, telling would never end
    // (it did, on the device). Samples are never due two clocks running, so the next clock
    // does.
    wire tell = missed != 64'd0 && cmd_ready && !tick;
    wire take = tick && !tell && missed == 64'd0 && in_ready;

    // ---- the blocks: two buffers of 256 words, one filled while the other goes out ----
    wire        out_valid;
    wire [31:0] out_word;
    wire        out_end;
    reg  [31:0] blocks [0:511];
    reg         fill = 1'b0;            // the buffer being filled
    reg  [7:0]  fill_at = 8'd0;
    reg  [1:0]  full = 2'b00;
    reg         empty_next = 1'b0;      // the buffer that goes out next
    wire        out_ready = !full[fill];

    packed_encoder #(
        .WIDTH(32)
    ) packer (
        .clk(clk),
        .rst(rst),
        .in_valid(take),
        .in_sample(pattern),
        .in_ready(in_ready),
        .finish(1'b0),
        .drop(tell),
        .drop_count(missed),
        .cmd_ready(cmd_ready),
        .out_valid(out_valid),
        .out_word(out_word),
        .out_end(out_end),
        .out_ready(out_ready)
    );

    // ---- the link ----
    wire        idle;
    wire        sent;
    wire [9:0]  index;
    reg  [31:0] word = 32'd0;
    reg  [25:0] frames = 26'd0;
    // Not in the clock in which `sent` is high: the buffer is let go in that one.
    wire        start = idle && !sent && owed != 8'd0 && full[empty_next];
    wire        link_clock;
    wire        link_request;
    wire        link_valid;
    wire        link_drive;
    wire [31:0] link_data;

    hspi_sender #(
        .HALF(HALF)
    ) sender (
        .clk(clk),
        .start(start),
        .user(frames),
        .last(10'd255),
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

    // ---- the light ----
    reg [TICK_BITS:0]   counter = {(TICK_BITS + 1) {1'b0}};
    reg [TICK_BITS-1:0] green_left = {TICK_BITS{1'b0}};
    reg [TICK_BITS-1:0] red_left = {TICK_BITS{1'b0}};

    always @(posedge clk) begin
        if (rst) reset_left <= reset_left - 4'h1;
        credit_met <= credit_pin;
        credit_now <= credit_met;
        credit_before <= credit_now;
        if (settled != 2'd3) settled <= settled + 2'd1;
        if (credit) running <= 1'b1;
        // A credit while 255 frames are owed is lost; the MCU does not give that many.
        if (credit && !start) begin
            if (owed != 8'hFF) owed <= owed + 8'd1;
        end else if (start && !credit) begin
            owed <= owed - 8'd1;
        end

        if (running) divider <= tick ? 16'd0 : divider + 16'd1;
        if (tick) next_index <= next_index + 64'd1;
        // A sample that is due and not taken is missed; telling the packer clears the count.
        if (tell) missed <= 64'd0;
        else if (tick && !take) missed <= missed + 64'd1;

        // The packer's words into the buffer being filled; a whole block makes it full.
        // Its outputs mean nothing while it is held in reset.
        if (!rst && out_valid && out_ready) begin
            blocks[{fill, fill_at}] <= out_word;
            fill_at <= fill_at + 8'd1;
            if (out_end) begin
                fill_at <= 8'd0;
                fill <= !fill;
            end
        end
        // The sender asks for word `index`, and takes it two clocks later at the earliest.
        word <= blocks[{empty_next, index[7:0]}];
        if (sent) begin
            empty_next <= !empty_next;
            frames <= frames + 26'd1;
        end
        // `full` is set for the buffer being filled and cleared for the one that went out;
        // the two are never the same buffer in one clock.
        full <= (full | ((!rst && out_valid && out_ready && out_end) ? (2'b01 << fill) : 2'b00))
                & ~(sent ? (2'b01 << empty_next) : 2'b00);

        counter <= counter + 1'b1;
        if (sent) green_left <= {TICK_BITS{1'b1}};
        else if (green_left != {TICK_BITS{1'b0}}) green_left <= green_left - 1'b1;
        if (tick && !take) red_left <= {TICK_BITS{1'b1}};
        else if (red_left != {TICK_BITS{1'b0}}) red_left <= red_left - 1'b1;
    end

    wire green = green_left != {TICK_BITS{1'b0}};
    wire red = red_left != {TICK_BITS{1'b0}};

    assign to_mcu = {1'b0, link_valid, link_request, link_clock};
    wire [31:0] probe = {owed, fill_at, 1'b0, tell, idle, missed != 64'd0, out_ready, out_valid,
                         cmd_ready, in_ready, running, owed != 8'd0, empty_next, fill, full};
    assign mcu_data = link_drive ? link_data : (PROBE != 0 ? probe : 32'bz);
    assign led_red_n   = !red;
    assign led_green_n = !green;
    assign led_blue_n  = !(counter[TICK_BITS] && !green && !red);
    assign pwm_out = 4'b0000;

endmodule

`default_nettype wire
