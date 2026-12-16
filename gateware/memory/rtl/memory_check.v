// SPDX-License-Identifier: Apache-2.0
//
// The memory's long test (README.md, "The bench design"): it calibrates the PHY's read side,
// then fills the whole FIFO, all 512 MB, and empties it again, over and over, checking every
// word, and reports as it goes. The report is a word the stream core samples; it shows each of
// eight words in turn for 2^16 clocks (655 us), the word's number in its top four bits:
//
//   8 latency 000 found        the calibration: the latency taken, the pins that found a slot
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
// latency at which every pin found a slot is kept. The words are those of memory_sweep.v.

`default_nettype none

module memory_check #(
    parameter WORDS = 32,
    parameter WORD_BITS = 25            // the FIFO's size: 2^WORD_BITS words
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

    output reg  [31:0]  report = 32'd0
);

    function [127:0] word_of(input [31:0] n);
        word_of = {n ^ 32'hA5A5_0000, ~n, {n[15:0], n[31:16]} ^ 32'h3C3C_C3C3, n};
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

    localparam S_WAIT = 3'd0, S_WRITE = 3'd1, S_READ = 3'd2, S_SETTLE = 3'd3, S_NEXT = 3'd4,
               S_FILL = 3'd5, S_DRAIN = 3'd6;
    reg [2:0]  state = S_WAIT;
    reg [3:0]  slot = 4'd0;
    reg [7:0]  count = 8'd0;
    reg [15:0] good = 16'hFFFF;
    reg [15:0] found = 16'd0;
    reg [27:0] bad = 28'd0;
    reg [47:0] checked = 48'd0;
    reg [15:0] bad_pins = 16'd0;
    reg [27:0] bad_low = 28'd0, bad_high = 28'd0;
    reg [15:0] rotate = 16'd0;
    reg [2:0]  shown = 3'd0;
    integer pin;

    always @(posedge clk) begin
        taken <= rd_valid && rd_ready;
        got <= rd_data;
        want <= word_of(next_out);
        if (wr_valid && wr_ready) next_in <= next_in + 1;
        if (rd_valid && rd_ready) next_out <= next_out + 1;
        if (taken) begin
            good <= good & good_pins(got, want);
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
            S_WAIT: if (started) begin
                // every pin tried at slot 0 first
                read_shift <= 64'd0;
                good <= 16'hFFFF;
                state <= S_WRITE;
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
                for (pin = 0; pin < 16; pin = pin + 1)
                    if (good[pin] && !found[pin]) read_shift[pin*4 +: 4] <= slot;
                found <= found | good;
                good <= 16'hFFFF;
                state <= S_WRITE;
                if ((found | good) == 16'hFFFF) begin
                    found <= 16'hFFFF;
                    state <= S_FILL;
                end else if (slot != 4'd8) begin
                    slot <= slot + 1'b1;
                    for (pin = 0; pin < 16; pin = pin + 1)
                        if (!(found[pin] || good[pin])) read_shift[pin*4 +: 4] <= slot + 1'b1;
                end else begin
                    // no slot for some pin at this latency: the next one, from the start
                    slot <= 4'd0;
                    found <= 16'd0;
                    read_shift <= 64'd0;
                    read_latency <= read_latency + 1'b1;
                end
            end
            S_FILL: begin                       // write until the FIFO is full
                wr_valid <= 1'b1;
                rd_ready <= 1'b0;
                if (used == (1 << WORD_BITS)) begin
                    wr_valid <= 1'b0;
                    state <= S_DRAIN;
                end
            end
            default: begin                      // read until it is empty
                rd_ready <= 1'b1;
                if (used == 0 && !(rd_valid && rd_ready)) begin
                    rd_ready <= 1'b0;
                    state <= S_FILL;
                end
            end
        endcase
        rotate <= rotate + 1'b1;
        if (rotate == 16'hFFFF) shown <= shown + 1'b1;
        case (shown)
            3'd0: report <= {4'h8, read_latency, 8'd0, found};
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
