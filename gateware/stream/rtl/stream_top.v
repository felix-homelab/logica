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
// Two clocks. The samples, the packer and the filling of the two block buffers run on the
// board's 50 MHz oscillator. The link runs on `link_clk`: with MCU_CLOCK = 1 (the default) the
// clock the MCU's HSPI block puts out on its HTCLK line, 120 MHz with our firmware and running
// only while the block is on; with MCU_CLOCK = 0 the oscillator, as in the send design. The
// sender makes the link's clock from it at half its rate: 60 MHz or 25 MHz. The buffers are
// where the two meet: each has a flag in each clock, a toggle, that says it was filled or
// emptied, and each side sees the other's through two registers, so it only ever sees a
// buffer full or empty later than it became so, never sooner.
//
// The data lines are driven only while a frame's words go out. The frame's 26 free header
// bits hold the count of frames sent, from 0.
//
// The light: blue, on and off about every 0.7 s, shows that the design is loaded; green for
// a moment after a frame went out; red for about 0.3 s after samples were dropped. The four
// PWM outputs are held low (off).

`default_nettype none

module stream_top #(
    parameter DIVIDE = 50,      // a sample every DIVIDE clocks of 50 MHz, 2 or more: 1 MS/s
    parameter MCU_CLOCK = 1,    // 1: the link on the MCU's clock; 0: on the oscillator
    parameter HALF = 1,         // half a period of the link's clock, in clocks of `link_clk`
    parameter TICK_BITS = 24,   // the light: red lasts 2^TICK_BITS clocks of 50 MHz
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
    wire link_clk = MCU_CLOCK != 0 ? from_mcu[0] : clk_50m;
    wire mcu_ready = from_mcu[3];
    wire credit_pin = from_mcu[4];

    // The packer's registers have no values of their own: it is held in reset for the
    // design's first 16 clocks.
    reg [3:0] reset_left = 4'hF;
    wire      rst = reset_left != 4'h0;

    // =====================================================================================
    // The oscillator's side: samples, packer, filling the buffers
    // =====================================================================================

    // Sampling starts at the first change of the credit line. Its level when the design
    // starts is not a change: the first two clocks only learn it.
    reg       start_met = 1'b0;
    reg       start_now = 1'b0;
    reg       start_before = 1'b0;
    reg [1:0] start_settled = 2'd0;
    reg       running = 1'b0;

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

    // The two buffers of 256 words. `filled[b]` turns over when buffer b has been filled,
    // `emptied[b]` (on the link's side) when it has gone out: b is full while they differ.
    wire        out_valid;
    wire [31:0] out_word;
    wire        out_end;
    reg  [31:0] blocks [0:511];
    reg         fill = 1'b0;            // the buffer being filled
    reg  [7:0]  fill_at = 8'd0;
    reg  [1:0]  filled = 2'b00;
    reg  [1:0]  emptied;                // the link's side's, below
    reg  [1:0]  emptied_met = 2'b00;
    reg  [1:0]  emptied_seen = 2'b00;
    wire [1:0]  full_here = filled ^ emptied_seen;
    wire        out_ready = !rst && !full_here[fill];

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

    reg [TICK_BITS:0]   counter = {(TICK_BITS + 1) {1'b0}};
    reg [TICK_BITS-1:0] red_left = {TICK_BITS{1'b0}};

    always @(posedge clk) begin
        if (rst) reset_left <= reset_left - 4'h1;

        start_met <= credit_pin;
        start_now <= start_met;
        start_before <= start_now;
        if (start_settled != 2'd3) start_settled <= start_settled + 2'd1;
        if (start_settled == 2'd3 && start_now != start_before) running <= 1'b1;

        if (running) divider <= tick ? 16'd0 : divider + 16'd1;
        if (tick) next_index <= next_index + 64'd1;
        // A sample that is due and not taken is missed; telling the packer clears the count.
        if (tell) missed <= 64'd0;
        else if (tick && !take) missed <= missed + 64'd1;

        emptied_met <= emptied;
        emptied_seen <= emptied_met;
        // The packer's words into the buffer being filled; a whole block turns it over.
        if (out_valid && out_ready) begin
            blocks[{fill, fill_at}] <= out_word;
            fill_at <= fill_at + 8'd1;
            if (out_end) begin
                fill_at <= 8'd0;
                fill <= !fill;
                filled[fill] <= !filled[fill];
            end
        end

        counter <= counter + 1'b1;
        if (tick && !take) red_left <= {TICK_BITS{1'b1}};
        else if (red_left != {TICK_BITS{1'b0}}) red_left <= red_left - 1'b1;
    end

    // =====================================================================================
    // The link's side: credits, the sender, emptying the buffers
    // =====================================================================================

    reg       credit_met = 1'b0;
    reg       credit_now = 1'b0;
    reg       credit_before = 1'b0;
    reg [1:0] settled = 2'd0;
    wire      credit = (settled == 2'd3) && (credit_now != credit_before);
    reg [7:0] owed = 8'd0;

    initial emptied = 2'b00;
    reg  [1:0]  filled_met = 2'b00;
    reg  [1:0]  filled_seen = 2'b00;
    wire [1:0]  full_there = filled_seen ^ emptied;
    reg         empty_next = 1'b0;      // the buffer that goes out next

    wire        idle;
    wire        sent;
    wire [9:0]  index;
    reg  [31:0] word = 32'd0;
    reg  [25:0] frames = 26'd0;
    // Not in the clock in which `sent` is high: the buffer is let go in that one.
    wire        start = idle && !sent && owed != 8'd0 && full_there[empty_next];
    wire        link_clock;
    wire        link_request;
    wire        link_valid;
    wire        link_drive;
    wire [31:0] link_data;

    hspi_sender #(
        .HALF(HALF)
    ) sender (
        .clk(link_clk),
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

    reg [7:0] green_left = 8'd0;

    always @(posedge link_clk) begin
        credit_met <= credit_pin;
        credit_now <= credit_met;
        credit_before <= credit_now;
        if (settled != 2'd3) settled <= settled + 2'd1;
        // A credit while 255 frames are owed is lost; the MCU does not give that many.
        if (credit && !start) begin
            if (owed != 8'hFF) owed <= owed + 8'd1;
        end else if (start && !credit) begin
            owed <= owed - 8'd1;
        end

        filled_met <= filled;
        filled_seen <= filled_met;
        // The sender asks for word `index`, and takes it two clocks later at the earliest.
        word <= blocks[{empty_next, index[7:0]}];
        if (sent) begin
            emptied[empty_next] <= !emptied[empty_next];
            empty_next <= !empty_next;
            frames <= frames + 26'd1;
        end

        // Green for 255 clocks of the link's: a blink, to the eye a glow while frames go.
        if (sent) green_left <= 8'hFF;
        else if (green_left != 8'd0) green_left <= green_left - 8'd1;
    end

    wire green = green_left != 8'd0;
    wire red = red_left != {TICK_BITS{1'b0}};

    wire [31:0] probe = {owed, fill_at, 1'b0, tell, idle, missed != 64'd0, out_ready, out_valid,
                         cmd_ready, in_ready, running, owed != 8'd0, empty_next, fill, full_here};
    assign to_mcu = {1'b0, link_valid, link_request, link_clock};
    assign mcu_data = link_drive ? link_data : (PROBE != 0 ? probe : 32'bz);
    assign led_red_n   = !red;
    assign led_green_n = !green;
    assign led_blue_n  = !(counter[TICK_BITS] && !green && !red);
    assign pwm_out = 4'b0000;

endmodule

`default_nettype wire
