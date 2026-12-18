// SPDX-License-Identifier: Apache-2.0
//
// The memory's long test (README.md, "The bench design"): it calibrates the PHY's read side,
// then fills the whole FIFO, all 512 MB, and empties it again, over and over, checking every
// word, and reports as it goes. The report is a word the stream core samples; it shows each of
// eight words in turn for 2^16 clocks (655 us), the word's number in its top four bits:
//
//   8 latency 000 passed 0000 found
//                               the calibration: the latency taken, whether the words read
//                               after it were right (bit 20), the pins that found a slot
//   9 filling 000 bad pins     the pins that ever gave back a wrong bit
//   a bad words[27:0]          words with a wrong bit on pins 0 to 7, up to 2^28 - 1
//   b checked[47:20]           words checked, in 2^20s
//   c slots of pins 0 to 6     each pin's slot, 4 bits from pin 0 up
//   d slots of pins 7 to 13
//   e 0 slots of pins 14, 15
//   f bad words[27:0]          words with a wrong bit on pins 8 to 15
//
// Calibration: at each latency in turn, each slot 0 to 8 is tried with 32 words written and
// read back; each pin takes the first slot at which it gave back all its bits. The first
// latency at which every pin found a slot is kept; if none, after all 16, the one at which
// the most did, so that one byte's trouble does not hide the other's (the pins without a
// slot then show as bad). The words are those of memory_sweep.v.
//
// What it found is then tried: 2^VERIFY_BITS words written and read back. 32 words can come
// back right from a memory that then gives wrong ones (README.md, "Loads that go wrong").
// `passed` says that every pin found a slot and every word of the trial was right; the test
// goes on either way, so that it shows what is wrong.
//
// With WRITE_SWEEP, instead of filling the whole memory, it steps both strobes' output delays
// through all 128 settings (a MOVE pulse each, LOAD_N at the end back to the start); at each it
// calibrates again from the start, writes and reads 2^SWEEP_BITS words, and reports two words,
// the second held until the next setting's:
//
//   6 delay[6:0] latency[3:0] found[15:0] 0
//   7 delay[6:0] upper-found lower-found bad words upper[9:0] lower[8:0]   (both stop at full)
//
// With MIXED, the long test writes and reads at once: while it fills, it also reads, and while
// it empties, it also writes, each on a random half of the clocks, so that the memory turns
// between writing and reading all the time, as it does under a capture, and every word is
// still checked.
//
// With HAND_OVER it only calibrates: then it lets go of the FIFO, empty, and says so with
// `calibrated`, for a design that uses the memory (memory_top.v, CHECK = 3). A calibration
// that did not pass never says so: the design then goes without the memory.

`default_nettype none

module memory_check #(
    parameter WORDS = 32,
    parameter WORD_BITS = 25,           // the FIFO's size: 2^WORD_BITS words
    parameter WRITE_SWEEP = 0,
    parameter SWEEP_BITS = 15,          // words at each setting of the sweep: 2^SWEEP_BITS
    parameter HAND_OVER = 0,
    parameter MIXED = 0,
    parameter VERIFY_BITS = 16          // words read to try the calibration: 2^VERIFY_BITS
) (
    input  wire         clk,
    input  wire         started,

    output reg          wr_valid = 1'b0,
    output wire [127:0] wr_data,
    input  wire         wr_ready,
    input  wire [127:0] rd_data,
    input  wire         rd_valid,
    output reg          rd_ready = 1'b0,
    input  wire [WORD_BITS:0] used,

    output reg  [63:0]  read_shift = 64'd0,
    output reg  [3:0]   read_latency = 4'd0,
    output wire         calibrated,         // with HAND_OVER: done, and the FIFO let go
    output reg          passed = 1'b0,      // every pin a slot, and the words tried after it right
    output reg  [1:0]   dqs_move = 2'b00,       // a falling edge moves a byte's strobe a step
    output reg          dqs_load_n = 1'b1,      // low: both strobes back to their start

    output reg  [31:0]  report = 32'd0
);

    // Beat b's 16 bits: the count's low half turned left by 2b, its high half and a constant
    // of the beat's on top. So pin p sees bits p, p - 2, ... p - 14 of the count in its 8
    // beats, at least two of which change from one word to the next among any 32, and a
    // burst taken a slot or a word off cannot look right (README.md, "The long test").
    function [127:0] word_of(input [31:0] n);
        integer b;
        reg [31:0] twice;
        begin
            twice = {n[15:0], n[15:0]};
            for (b = 0; b < 8; b = b + 1)
                word_of[16*b +: 16] = (twice >> (16 - 2*b)) ^ n[31:16] ^ beat_constant(b);
        end
    endfunction

    function [15:0] beat_constant(input integer b);
        case (b)
            0: beat_constant = 16'h0000;
            1: beat_constant = 16'hFFFF;
            2: beat_constant = 16'h5A5A;
            3: beat_constant = 16'hA5A5;
            4: beat_constant = 16'h3C3C;
            5: beat_constant = 16'hC3C3;
            6: beat_constant = 16'h0FF0;
            default: beat_constant = 16'hF00F;
        endcase
    endfunction

    function [15:0] good_pins(input [127:0] got, input [127:0] want);
        integer pin, beat;
        begin
            good_pins = 16'hFFFF;
            for (pin = 0; pin < 16; pin = pin + 1)
                for (beat = 0; beat < 8; beat = beat + 1)
                    if (got[16*beat + pin] != want[16*beat + pin]) good_pins[pin] = 1'b0;
        end
    endfunction

    reg [31:0] next_in = 0, next_out = 0;
    assign wr_data = word_of(next_in);
    // the comparison a clock later, to keep it off the path from the FIFO
    reg         taken = 1'b0;
    reg [127:0] got = 128'd0, want = 128'd0;

    localparam S_WAIT = 4'd0, S_WRITE = 4'd1, S_READ = 4'd2, S_SETTLE = 4'd3, S_NEXT = 4'd4,
               S_FILL = 4'd5, S_DRAIN = 4'd6, S_STEP = 4'd7, S_TRY_FILL = 4'd8,
               S_TRY_DRAIN = 4'd9, S_TRY_END = 4'd10;
    localparam VERIFY = WRITE_SWEEP == 0;
    localparam [WORD_BITS:0] TRIED = VERIFY_BITS < WORD_BITS ? 1 << VERIFY_BITS : 1 << (WORD_BITS - 1);
    localparam [WORD_BITS:0] FILLED = WRITE_SWEEP ? 1 << SWEEP_BITS : 1 << WORD_BITS;
    reg [6:0]  delay_at = 7'd0;
    reg [3:0]  state = S_WAIT;
    assign calibrated = HAND_OVER != 0 && state == S_FILL && passed;
    reg        tried_bad = 1'b0;
    reg [3:0]  slot = 4'd0;
    reg [7:0]  count = 8'd0;
    reg [15:0] good = 16'hFFFF;
    reg [15:0] found = 16'd0;
    reg [27:0] bad = 28'd0;
    reg [47:0] checked = 48'd0;
    reg [15:0] bad_pins = 16'd0;
    reg [27:0] bad_low = 28'd0, bad_high = 28'd0;
    reg [15:0] rotate = 16'd0;
    // the latency at which the most pins found a slot so far, and what they found
    reg [4:0]  best_count = 5'd0;
    reg [3:0]  best_latency = 4'd0;
    reg [63:0] best_shift = 64'd0;
    reg [15:0] best_found = 16'd0;
    reg [63:0] shift_now;
    reg [15:0] found_now;
    reg [4:0]  count_now;
    reg [2:0]  shown = 3'd0;
    reg [15:0] coin = 16'hACE1;         // the random half of the clocks, with MIXED
    integer pin;

    always @(posedge clk) begin
        coin <= {coin[14:0], coin[15] ^ coin[13] ^ coin[12] ^ coin[10]};
        taken <= rd_valid && rd_ready;
        got <= rd_data;
        want <= word_of(next_out);
        if (wr_valid && wr_ready) next_in <= next_in + 1;
        if (rd_valid && rd_ready) next_out <= next_out + 1;
        if (taken) begin
            good <= good & good_pins(got, want);
            if (state >= S_TRY_FILL && got != want) tried_bad <= 1'b1;
            if (state == S_FILL || state == S_DRAIN) begin
                checked <= checked + 1'b1;
                bad_pins <= bad_pins | ~good_pins(got, want);
                if (got != want && bad != 28'hFFF_FFFF) bad <= bad + 1'b1;
                if ((good_pins(got, want) & 16'h00FF) != 16'h00FF && bad_low != 28'hFFF_FFFF)
                    bad_low <= bad_low + 1'b1;
                if ((good_pins(got, want) & 16'hFF00) != 16'hFF00 && bad_high != 28'hFFF_FFFF)
                    bad_high <= bad_high + 1'b1;
            end
        end

        case (state)
            S_WAIT: begin
                dqs_load_n <= 1'b0;             // the strobes at their start
                if (started) begin
                    // every pin tried at slot 0 first
                    dqs_load_n <= 1'b1;
                    read_shift <= 64'd0;
                    good <= 16'hFFFF;
                    state <= S_WRITE;
                end
            end
            S_WRITE: begin
                wr_valid <= 1'b1;
                if (wr_valid && wr_ready) begin
                    if (count == WORDS - 1) begin
                        wr_valid <= 1'b0;
                        count <= 8'd0;
                        state <= S_READ;
                    end else count <= count + 1'b1;
                end
            end
            S_READ: begin
                rd_ready <= 1'b1;
                if (used == 0 && !(rd_valid && rd_ready)) begin
                    rd_ready <= 1'b0;
                    count <= 8'd40;
                    state <= S_SETTLE;
                end
            end
            S_SETTLE: begin
                if (count != 0) count <= count - 1'b1;
                else state <= S_NEXT;
            end
            S_NEXT: begin
                // the pins good at this slot and without one yet take it
                shift_now = read_shift;
                for (pin = 0; pin < 16; pin = pin + 1)
                    if (good[pin] && !found[pin]) shift_now[pin*4 +: 4] = slot;
                found_now = found | good;
                count_now = 5'd0;
                for (pin = 0; pin < 16; pin = pin + 1) count_now = count_now + found_now[pin];
                read_shift <= shift_now;
                found <= found | good;
                good <= 16'hFFFF;
                state <= S_WRITE;
                if ((found | good) == 16'hFFFF) begin
                    found <= 16'hFFFF;
                    state <= VERIFY ? S_TRY_FILL : S_FILL;
                end else if (slot != 4'd8) begin
                    slot <= slot + 1'b1;
                    for (pin = 0; pin < 16; pin = pin + 1)
                        if (!(found[pin] || good[pin])) read_shift[pin*4 +: 4] <= slot + 1'b1;
                end else if (read_latency != 4'd15) begin
                    // no slot for some pin at this latency: the next one, from the start
                    if (count_now > best_count) begin
                        best_count <= count_now;
                        best_latency <= read_latency;
                        best_shift <= shift_now;
                        best_found <= found_now;
                    end
                    slot <= 4'd0;
                    found <= 16'd0;
                    read_shift <= 64'd0;
                    read_latency <= read_latency + 1'b1;
                end else begin
                    // none had them all: the best, and test
                    if (count_now > best_count) begin
                        found <= found_now;
                    end else begin
                        read_latency <= best_latency;
                        read_shift <= best_shift;
                        found <= best_found;
                    end
                    state <= S_FILL;
                end
            end
            S_FILL: if (!HAND_OVER) begin       // write until the FIFO is full
                wr_valid <= 1'b1;
                rd_ready <= MIXED != 0 && coin[0];
                if (used == FILLED) begin
                    wr_valid <= 1'b0;
                    state <= S_DRAIN;
                end
            end
            S_DRAIN: begin                      // read until it is empty
                rd_ready <= 1'b1;
                // a write offered stays offered until taken
                if (!wr_valid || wr_ready) wr_valid <= MIXED != 0 && coin[0];
                if (used == 0 && !(rd_valid && rd_ready)) begin
                    rd_ready <= 1'b0;
                    wr_valid <= 1'b0;
                    state <= WRITE_SWEEP ? S_STEP : S_FILL;
                    count <= 8'd40;
                end
            end
            S_TRY_FILL: begin                   // what it found, tried on more words
                wr_valid <= 1'b1;
                if (used >= TRIED) begin
                    wr_valid <= 1'b0;
                    state <= S_TRY_DRAIN;
                end
            end
            S_TRY_DRAIN: begin
                wr_valid <= 1'b0;
                rd_ready <= 1'b1;
                if (!wr_valid && used == 0 && !(rd_valid && rd_ready)) begin
                    rd_ready <= 1'b0;
                    count <= 8'd40;
                    state <= S_TRY_END;
                end
            end
            S_TRY_END: begin
                if (count != 0) count <= count - 1'b1;
                else begin
                    passed <= !tried_bad;
                    state <= S_FILL;
                end
            end
            S_STEP: begin                       // report, move the strobes, again
                if (count == 8'd40)
                    report <= {4'h6, delay_at, read_latency, found, 1'b0};
                if (count == 8'd20)
                    report <= {4'h7, delay_at, &found[15:8], &found[7:0],
                               bad_high > 28'd1023 ? 10'd1023 : bad_high[9:0],
                               bad_low > 28'd511 ? 9'd511 : bad_low[8:0]};
                if (delay_at == 7'd127) dqs_load_n <= !(count <= 8'd8 && count > 8'd4);
                else dqs_move <= (count <= 8'd8 && count > 8'd4) ? 2'b11 : 2'b00;
                if (count != 0) count <= count - 1'b1;
                else begin
                    delay_at <= delay_at + 1'b1;
                    bad_low <= 28'd0;
                    bad_high <= 28'd0;
                    read_latency <= 4'd0;
                    best_count <= 5'd0;
                    slot <= 4'd0;
                    found <= 16'd0;
                    good <= 16'hFFFF;
                    read_shift <= 64'd0;
                    state <= S_WRITE;
                end
            end
            default: state <= S_WAIT;
        endcase
        rotate <= rotate + 1'b1;
        if (rotate == 16'hFFFF) shown <= shown + 1'b1;
        if (!WRITE_SWEEP) case (shown)
            3'd0: report <= {4'h8, read_latency, 3'd0, passed, 4'd0, found};
            3'd1: report <= {4'h9, 3'd0, state == S_FILL, 8'd0, bad_pins};
            3'd2: report <= {4'ha, bad_low};
            3'd3: report <= {4'hb, checked[47:20]};
            3'd4: report <= {4'hc, read_shift[27:0]};
            3'd5: report <= {4'hd, read_shift[55:28]};
            3'd6: report <= {4'he, 20'd0, read_shift[63:56]};
            default: report <= {4'hf, bad_high};
        endcase
    end

endmodule

`default_nettype wire
