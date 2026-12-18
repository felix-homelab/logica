// SPDX-License-Identifier: Apache-2.0
//
// Sends frames to the HSPI block of the MCU, a CH569, as that block wants them
// (firmware/hspi-research.md): the request, the MCU's ready, then with valid high one word in
// each period of the clock that goes with them: a header with the frame's number and 26 bits
// of the sender's choosing, the payload, and a CRC-32 of both.
//
// The clock to the MCU is made here, from `clk`: one period is 2 * HALF clocks. The words,
// valid and request change where that clock falls, and the MCU takes them where it rises,
// HALF clocks later. All of them leave through registers of the same clock, so what the MCU
// sees does not depend on any path in here.
//
// With HALF = 0 a word goes in every clock, and the clock to the MCU is `clk` itself: it is
// not made here (`link_clock` stays low) but sent back by whoever has this sender, inverted,
// through an output register of the FPGA's I/O, with the words, valid and request through
// registers of the same kind, so that they change where that clock falls
// (gateware/stream/rtl/stream_core.v). `index` then runs one word ahead: `word` must be word
// `index` one clock after `index` changed, where with HALF of 1 or more it has two.
//
// It only sends. The MCU's acknowledge has to be off, and what the MCU sends is for a receiver
// beside it (gateware/hear). For that, a frame gives way while it has not begun: with `yield`
// high (the MCU asks to send) before the MCU's ready, the request is taken back, the frame is
// dropped and `withdrawn` says so; whoever asked for it asks again later. That is how the open
// project's design gives way (firmware/hspi-research.md, section 3.4).

`default_nettype none

module hspi_sender #(
    // Half a period of the clock to the MCU, in clocks of `clk`: 1 gives half of `clk`,
    // 25 MHz from the board's 50 MHz. 0: `clk` itself (above).
    parameter HALF = 1,
    // Periods between the MCU's ready and the first word. The one design known to work
    // against this block waits 7; whether fewer do is not known.
    parameter WAIT = 7
) (
    input  wire        clk,

    // While idle: the next frame's number is 0 again (the MCU's block starts from 0 when it
    // is switched on).
    input  wire        zero,
    // The MCU asks to send: a frame not yet begun gives way. Tie low where nothing receives.
    input  wire        yield,
    output reg         withdrawn = 1'b0,

    // A frame is asked for with `start` in a clock in which `idle` is high. It has
    // `last` + 1 payload words; `word` must be the payload word number `index`, and may
    // change only with `index`. While no frame's words go, `index` is 0.
    input  wire        start,
    input  wire [25:0] user,
    input  wire [9:0]  last,
    output wire        idle,
    output reg  [9:0]  index = 10'd0,
    input  wire [31:0] word,
    // High for one clock when a frame is out and the MCU has taken its ready back.
    output reg         sent = 1'b0,

    // The link. `link_ready` comes straight from the pin.
    output reg         link_clock = 1'b0,
    output reg         link_request = 1'b0,
    output reg         link_valid = 1'b0,
    output reg  [31:0] link_data = 32'd0,
    output reg         link_drive = 1'b0,   // the data lines are ours while this is high
    input  wire        link_ready
);

    function [31:0] crc32_word(input [31:0] before, input [31:0] value);
        integer bit;
        reg [31:0] now;
        begin
            now = before ^ value;  // the bytes go in lowest first, as do their bits
            for (bit = 0; bit < 32; bit = bit + 1)
                now = now[0] ? (now >> 1) ^ 32'hEDB8_8320 : now >> 1;
            crc32_word = now;
        end
    endfunction

    localparam [2:0] IDLE = 3'd0, ASKED = 3'd1, WAITING = 3'd2, HEADER = 3'd3, PAYLOAD = 3'd4,
                     CHECK = 3'd5, ENDING = 3'd6, RELEASED = 3'd7;

    reg [2:0]  state = IDLE;
    reg [3:0]  number = 4'd0;      // the frame's number, which the MCU counts with us
    reg [31:0] crc = 32'hFFFF_FFFF;
    reg [7:0]  waited = 8'd0;
    reg [25:0] user_kept = 26'd0;
    reg [9:0]  last_kept = 10'd0;
    // The payload word that goes out now. `index` is the same, or with HALF = 0 one more.
    reg [9:0]  at = 10'd0;

    // The MCU's ready has no clock in common with us: two registers before it is used.
    reg ready_met = 1'b0;
    reg ready = 1'b0;

    // Counts the clocks of half a period; the clock to the MCU turns over when it runs out.
    // 26 bits: HALF may be as much as a second's worth of clocks, for a link slow enough
    // to be watched by hand.
    reg [25:0] phase = 26'd0;
    wire       turn = phase == HALF - 1;
    // The clock in which the clock to the MCU falls: everything else changes here.
    wire       step = HALF == 0 || turn && link_clock;

    assign idle = state == IDLE;

    wire [31:0] header = {2'b00, number, user_kept};

    always @(posedge clk) begin
        ready_met <= link_ready;
        ready <= ready_met;

        phase <= turn ? 26'd0 : phase + 26'd1;
        if (turn && HALF != 0) link_clock <= !link_clock;

        sent <= 1'b0;
        withdrawn <= 1'b0;

        if (state == IDLE) begin
            if (zero) number <= 4'd0;
            if (start) begin
                user_kept <= user;
                last_kept <= last;
                state <= ASKED;
            end
        end else if (step && (state == ASKED || state == WAITING) && yield && !ready) begin
            link_request <= 1'b0;
            withdrawn <= 1'b1;
            state <= IDLE;
        end else if (step) begin
            case (state)
                ASKED: begin
                    link_request <= 1'b1;
                    waited <= 8'd0;
                    state <= WAITING;
                end
                WAITING: begin
                    if (!ready) begin
                        waited <= 8'd0;
                    end else if (waited == WAIT - 1) begin
                        link_valid <= 1'b1;
                        link_drive <= 1'b1;
                        link_data <= header;
                        crc <= crc32_word(32'hFFFF_FFFF, header);
                        index <= HALF == 0 ? 10'd1 : 10'd0;
                        at <= 10'd0;
                        state <= HEADER;
                    end else begin
                        waited <= waited + 8'd1;
                    end
                end
                HEADER, PAYLOAD: begin
                    // `at` names the word that goes out now
                    link_data <= word;
                    crc <= crc32_word(crc, word);
                    index <= index + 10'd1;
                    at <= at + 10'd1;
                    state <= (at == last_kept) ? CHECK : PAYLOAD;
                end
                CHECK: begin
                    link_data <= ~crc;
                    state <= ENDING;
                end
                ENDING: begin
                    link_valid <= 1'b0;
                    link_drive <= 1'b0;
                    link_data <= 32'd0;
                    state <= RELEASED;
                end
                RELEASED: begin
                    link_request <= 1'b0;
                    if (!link_request && !ready) begin
                        number <= number + 4'd1;
                        index <= 10'd0;
                        sent <= 1'b1;
                        state <= IDLE;
                    end
                end
                default: state <= IDLE;
            endcase
        end
    end

endmodule

`default_nettype wire
