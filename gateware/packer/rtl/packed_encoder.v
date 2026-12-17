// SPDX-License-Identifier: Apache-2.0
//
// Packs samples into the blocks of Logica's packed sample stream
// (devices/fnirsi-dla/docs/packed-stream.md): 256 words with a number, the first sample's
// index and a CRC-32, holding runs where the signal stands still and plain samples where it
// does not. It decides as the reference encoder does (devices/fnirsi-dla/protocol,
// `packed::Encoder`), and the check in sim/ compares the two word for word.
//
// One sample is taken in a clock cycle. For each block two buffers are filled at once, the
// samples as they are and the same samples as runs; there are two such pairs, so that one
// block is sent while the next is filled. `in_ready` goes low only when a block is full
// while the one before it is still being sent.
//
// WIDTH is 8, 16 or 32: the channels of a sample. With DOUBLE the blocks come two words in a
// cycle, the earlier one in the low half of `out_word`: a block of 256 words is then sent in
// 128 cycles, so that a sample in every cycle is kept up with also where every sample
// differs (250 samples of 32 channels in a block of 256 words).
//
// Simulated, and placed and routed for its size and speed (../fit). It has not run on an
// FPGA, and it takes one sample in a cycle, which is not enough for the analyser's top rates.

`timescale 1ns / 1ps
`default_nettype none

module packed_encoder #(
    parameter WIDTH = 16,
    parameter DOUBLE = 0
) (
    input  wire             clk,
    input  wire             rst,

    // samples, one in each cycle in which in_valid and in_ready are high
    input  wire             in_valid,
    input  wire [WIDTH-1:0] in_sample,
    output wire             in_ready,

    // commands, taken in a cycle in which cmd_ready is high. A sample is offered alone, or with
    // a flush, which then takes it into the next block; a flush comes without other commands.
    // The packer does not check this: a sample offered with another command is taken as well.
    // finish: what is in work goes out as the capture's last block.
    // drop: drop_count samples were not taken here; the next block says so.
    // flush: what is in work goes out now, if it holds a sample (for lines that stand still).
    // skip: the capture's samples begin drop_count later (a trigger's window); for its start.
    // trigger: what is in work goes out, and the next block starts with the next sample, the
    //     one the trigger fired on, and says so.
    input  wire             finish,
    input  wire             drop,
    input  wire             flush,
    input  wire             skip,
    input  wire             trigger,
    input  wire [63:0]      drop_count,
    output wire             cmd_ready,

    // the blocks, word by word (two words with DOUBLE); out_end marks a block's last word
    output wire             out_valid,
    output wire [32*(DOUBLE+1)-1:0] out_word,
    output wire             out_end,
    input  wire             out_ready
);

    localparam PAYLOAD = 250;                          // words of samples in a block
    localparam PER_WORD = 32 / WIDTH;                  // plain samples in a word
    localparam PER_WORD_LOG2 = (WIDTH == 8) ? 2 : (WIDTH == 16) ? 1 : 0;
    localparam CAP = PAYLOAD * PER_WORD;               // plain samples in a block
    localparam TOKEN = (WIDTH == 32) ? 2 : 1;          // words of a run
    localparam COUNT_BITS = (WIDTH == 32) ? 32 : 32 - WIDTH;
    // Samples a block can hold: PAYLOAD / TOKEN runs of up to 2^COUNT_BITS each (a run stops
    // growing there), fewer than 2^(COUNT_BITS + 8); or CAP plain ones. A counter no wider
    // keeps its carry short: it comes after the decision to take a sample, at 100 MHz.
    localparam SAMPLE_BITS = COUNT_BITS + 8;
    localparam [1:0] WIDTH_CODE = (WIDTH == 8) ? 2'd0 : (WIDTH == 16) ? 2'd1 : 2'd2;

    // Two pairs of buffers, chosen by the top address bit. Each is kept as two memories, the
    // even words of the payload and the odd ones, so that a read gives two words: with DOUBLE
    // both go out, otherwise the one due. A run of 32 channels is two words already, and its
    // buffer is one memory, at the run's place in the block.
    localparam TW = COUNT_BITS + WIDTH;                // bits of a run
    reg [31:0]   plain_lo [0:255];
    reg [31:0]   plain_hi [0:255];
    reg [TW-1:0] token_lo [0:255];
    reg [TW-1:0] token_hi [0:255];

    // ---- the block being filled ----
    reg                  fill_set;
    reg [31:0]           sequence;
    reg [63:0]           first;       // index of the block's first sample
    // What a block that went, and samples that were dropped, add to `first`. The sum is made
    // in the cycle after, from these registers, so that the decision that a block goes does
    // not have a 64-bit sum behind it. No block can go in that cycle: see `cmd_ready`.
    reg                  add_pending;
    reg [63:0]           add_samples;
    reg [63:0]           add_dropped;
    reg [SAMPLE_BITS-1:0] samples;    // samples in the block
    reg                  dropped;
    reg                  marked;      // the block starts with the trigger's sample
    reg                  plain_live;  // the plain buffer still counts
    reg                  overflowed;  // the runs did not fit beside the plain samples
    reg                  run_valid;
    reg [WIDTH-1:0]      run_value;
    reg [COUNT_BITS-1:0] run_count;   // the run's length less one
    reg [7:0]            run_words;   // words of finished runs
    reg [31:0]           acc;         // plain samples waiting for their word to fill

    // ---- the block being sent ----
    reg        out_busy;
    reg        o_set;
    reg        o_plain;
    reg [7:0]  o_flags;
    reg [31:0] o_sequence;
    reg [63:0] o_first;
    reg [7:0]  o_used;
    reg [15:0] o_plain_samples;
    reg [7:0]  idx;
    reg [31:0] crc;

    wire [9:0] place = samples[9:0];
    wire [7:0] plain_word = place >> PER_WORD_LOG2;
    wire [4:0] plain_shift = (place & (PER_WORD - 1)) * WIDTH;
    wire       word_fills = (place & (PER_WORD - 1)) == PER_WORD - 1;
    wire [31:0] acc_next = acc | ({{(32 - WIDTH) {1'b0}}, in_sample} << plain_shift);

    wire same = run_valid && run_value == in_sample && !(&run_count);
    wire room = run_words + 2 * TOKEN <= PAYLOAD;
    wire fits = !run_valid || same || room;
    // The next sample ends the block: it fills the plain buffer and the runs did not fit, or
    // it does not fit the runs. While a block is still being sent it has to wait. (Waiting
    // whenever the plain buffer was full or there was no room for a new run, whatever the
    // sample, cost 8 cycles a block at a sample in every cycle: a block is 256 cycles to send
    // and the plain buffer holds 250 samples of 32 channels.)
    wire near_full = plain_live ? (place == CAP - 1 && (overflowed || !fits)) : !fits;

    wire command = finish || drop || flush || skip || trigger;
    // A command waits while a block is being sent, and for the one cycle in which `first`
    // is being brought up to date: a command can send a block, and the block takes `first`.
    // A sample cannot send one in that cycle: the block in work is empty, or one is being sent.
    // A flush is taken with a sample: what is in work goes, and the sample starts the next
    // block. Otherwise, at a sample in every cycle, each flush would leave the samples a cycle
    // further behind for good, and lines that stand still would drop a sample in each.
    // Neither `in_ready` nor a sample's taking look at the other commands: they are never
    // given with a sample (see the ports), so the samples do not wait on the logic that makes
    // the commands (the stream design's trigger compare, or its end of a capture), which was
    // too long a way at 100 MHz.
    assign cmd_ready = !out_busy && !add_pending;
    assign in_ready = (!flush || cmd_ready) && (!out_busy || !near_full);
    wire take = in_valid && in_ready;
    wire take_command = command && cmd_ready;
    wire flush_and_take = flush && take;

    wire [7:0] runs_used = run_words + (run_valid ? TOKEN : 0);
    // the sending side's next word counter and checksum (below)
    wire [7:0]  idx_next;
    wire [31:0] crc_next;
    wire [7:0] token_entry = run_words / TOKEN;

    function [31:0] crc32_word(input [31:0] before, input [31:0] word);
        integer bit;
        reg [31:0] value;
        begin
            value = before ^ word;  // the bytes go in lowest first, as do their bits
            for (bit = 0; bit < 32; bit = bit + 1)
                value = value[0] ? (value >> 1) ^ 32'hEDB8_8320 : value >> 1;
            crc32_word = value;
        end
    endfunction

    // Writes a word of plain samples, at its place in the payload.
    task put_plain(input set, input [7:0] at, input [31:0] value);
        begin
            if (at[0]) plain_hi[{set, at[7:1]}] <= value;
            else plain_lo[{set, at[7:1]}] <= value;
        end
    endtask

    // Writes a run, at its place among the runs.
    task put_token(input set, input [7:0] entry, input [TW-1:0] value);
        begin
            if (TOKEN == 2) token_lo[{set, entry[6:0]}] <= value;
            else if (entry[0]) token_hi[{set, entry[7:1]}] <= value;
            else token_lo[{set, entry[7:1]}] <= value;
        end
    endtask

    // Hands the block in work to the sending side and starts an empty one in the other pair.
    task send(input is_plain, input last, input [7:0] used, input [15:0] plain_samples);
        begin
            out_busy <= 1'b1;
            o_set <= fill_set;
            o_plain <= is_plain;
            o_flags <= {2'b00, marked, dropped, last, !is_plain, WIDTH_CODE};
            o_sequence <= sequence;
            o_first <= first;
            o_used <= used;
            o_plain_samples <= plain_samples;
            idx <= 8'd0;
            crc <= 32'hFFFF_FFFF;

            fill_set <= !fill_set;
            sequence <= sequence + 32'd1;
            samples <= {SAMPLE_BITS{1'b0}};
            dropped <= 1'b0;
            marked <= 1'b0;
            plain_live <= 1'b1;
            overflowed <= 1'b0;
            run_valid <= 1'b0;
            run_words <= 8'd0;
            acc <= 32'd0;
        end
    endtask

    // Sends what is in work, whichever way it holds its samples; for the commands.
    task send_as_it_is(input last);
        begin
            if (plain_live && overflowed) begin
                if ((place & (PER_WORD - 1)) != 0) put_plain(fill_set, plain_word, acc);
                send(1'b1, last, (place + PER_WORD - 1) >> PER_WORD_LOG2, {6'd0, place});
            end else begin
                if (run_valid) put_token(fill_set, token_entry, {run_count, run_value});
                send(1'b0, last, runs_used, 16'd0);
            end
        end
    endtask

    // Moves `first` on by the samples of a block that went and by samples that were dropped,
    // in the next cycle.
    task add(input [63:0] gone, input [63:0] lost);
        begin
            add_pending <= 1'b1;
            add_samples <= gone;
            add_dropped <= lost;
        end
    endtask

    // Makes the sample the first of the block that `send` has just started, in the other pair
    // of buffers; after `send`, so that what it sets wins.
    task start_with_sample;
        begin
            samples <= {{(SAMPLE_BITS-1){1'b0}}, 1'b1};
            run_valid <= 1'b1;
            run_value <= in_sample;
            run_count <= {COUNT_BITS{1'b0}};
            if (PER_WORD == 1) put_plain(!fill_set, 8'd0, {{(32 - WIDTH) {1'b0}}, in_sample});
            else acc <= {{(32 - WIDTH) {1'b0}}, in_sample};
        end
    endtask

    // Adds the sample to the runs; `fits` has said that it goes in.
    task add_to_runs;
        begin
            if (same) begin
                run_count <= run_count + 1'b1;
            end else begin
                if (run_valid) begin
                    put_token(fill_set, token_entry, {run_count, run_value});
                    run_words <= run_words + TOKEN;
                end
                run_valid <= 1'b1;
                run_value <= in_sample;
                run_count <= {COUNT_BITS{1'b0}};
            end
        end
    endtask

    always @(posedge clk) begin
        if (rst) begin
            fill_set <= 1'b0;
            sequence <= 32'd0;
            first <= 64'd0;
            add_pending <= 1'b0;
            samples <= {SAMPLE_BITS{1'b0}};
            dropped <= 1'b0;
            marked <= 1'b0;
            plain_live <= 1'b1;
            overflowed <= 1'b0;
            run_valid <= 1'b0;
            run_value <= {WIDTH{1'b0}};
            run_count <= {COUNT_BITS{1'b0}};
            run_words <= 8'd0;
            acc <= 32'd0;
            out_busy <= 1'b0;
            idx <= 8'd0;
            crc <= 32'hFFFF_FFFF;
        end else begin
            // ---- sending ----
            if (out_valid && out_ready) begin
                crc <= crc_next;
                idx <= idx_next;
                if (out_end) out_busy <= 1'b0;
            end

            if (add_pending) begin
                first <= first + add_samples + add_dropped;
                add_pending <= 1'b0;
            end

            // ---- filling ----
            if (flush_and_take && samples != {SAMPLE_BITS{1'b0}}) begin
                // the flush, and this sample starts the next block
                send_as_it_is(1'b0);
                add(samples, 64'd0);
                start_with_sample;
            end else if (take_command && !flush_and_take) begin
                if (finish) begin
                    send_as_it_is(1'b1);
                    add(samples, 64'd0);
                end else if (drop && drop_count != 64'd0) begin
                    if (samples != {SAMPLE_BITS{1'b0}}) send_as_it_is(1'b0);
                    add(samples, drop_count);
                    dropped <= 1'b1;
                end else if (skip && !drop && drop_count != 64'd0) begin
                    if (samples != {SAMPLE_BITS{1'b0}}) send_as_it_is(1'b0);
                    add(samples, drop_count);
                end else if (trigger && !drop && !skip) begin
                    if (samples != {SAMPLE_BITS{1'b0}}) begin
                        send_as_it_is(1'b0);
                        add(samples, 64'd0);
                    end
                    marked <= 1'b1;  // after send's, so that it holds for the next block
                end else if (flush && !drop && !skip && !trigger && samples != {SAMPLE_BITS{1'b0}}) begin
                    send_as_it_is(1'b0);
                    add(samples, 64'd0);
                end
            end else if (take && plain_live) begin
                if (word_fills) begin
                    put_plain(fill_set, plain_word, acc_next);
                    acc <= 32'd0;
                end else begin
                    acc <= acc_next;
                end
                if (!overflowed) begin
                    if (fits) add_to_runs;
                    else overflowed <= 1'b1;
                end
                samples <= samples + 1'b1;
                if (place == CAP - 1) begin
                    if (overflowed || !fits) begin
                        // full, and the runs did not fit: the plain block goes
                        send(1'b1, 1'b0, PAYLOAD, CAP);
                        add(CAP, 64'd0);
                    end else begin
                        plain_live <= 1'b0;
                    end
                end
            end else if (take) begin
                if (fits) begin
                    add_to_runs;
                    samples <= samples + 1'b1;
                end else begin
                    // the runs are full: the block goes, and this sample starts the next
                    put_token(fill_set, token_entry, {run_count, run_value});
                    send(1'b0, 1'b0, runs_used, 16'd0);
                    add(samples, 64'd0);
                    start_with_sample;
                end
            end
        end
    end

    // ---- the words of the block being sent ----
    // The buffers are read one cycle ahead, for the words that are due next: a pair of them,
    // the even word of the payload and the odd one after it.
    assign idx_next = (out_valid && out_ready) ? idx + (DOUBLE != 0 ? 8'd2 : 8'd1) : idx;
    wire [7:0] payload_next = idx_next - 8'd4;
    wire [7:0] payload_at = idx - 8'd4;
    wire [7:0] pair_next = {o_set, payload_next[7:1]};
    reg [63:0] plain_pair;
    reg [63:0] token_pair;
    always @(posedge clk) plain_pair <= {plain_hi[pair_next], plain_lo[pair_next]};
    generate
        if (TOKEN == 2) begin : g_two_words
            always @(posedge clk) token_pair <= token_lo[pair_next];
        end else begin : g_one_word
            always @(posedge clk) token_pair <= {token_hi[pair_next], token_lo[pair_next]};
        end
    endgenerate
    wire [63:0] payload_pair = o_plain ? plain_pair : token_pair;

    wire [8:0]  at = {1'b0, payload_at};
    wire [31:0] header = {16'h4C50, 8'd1, o_flags};
    wire [31:0] trailer = {o_plain_samples, 8'd0, o_used};
    // The word at `idx`, and with DOUBLE the one after it (but for the last, the checksum).
    reg [31:0] word_lo;
    reg [31:0] word_hi;
    always @* begin
        word_hi = 32'd0;
        if (DOUBLE != 0) begin
            case (idx)
                8'd0: begin word_lo = header; word_hi = o_sequence; end
                8'd2: begin word_lo = o_first[31:0]; word_hi = o_first[63:32]; end
                8'd254: word_lo = trailer;
                default: begin
                    word_lo = (at < o_used) ? payload_pair[31:0] : 32'd0;
                    word_hi = (at + 9'd1 < o_used) ? payload_pair[63:32] : 32'd0;
                end
            endcase
        end else begin
            case (idx)
                8'd0: word_lo = header;
                8'd1: word_lo = o_sequence;
                8'd2: word_lo = o_first[31:0];
                8'd3: word_lo = o_first[63:32];
                8'd254: word_lo = trailer;
                8'd255: word_lo = ~crc;
                default: word_lo = (at < o_used)
                                   ? (payload_at[0] ? payload_pair[63:32] : payload_pair[31:0])
                                   : 32'd0;
            endcase
        end
    end
    // The checksum after the word at `idx`; with DOUBLE also after the one after it. The last
    // pair is the trailer and the checksum of all before, the trailer included.
    wire [31:0] crc_lo = crc32_word(crc, word_lo);
    assign crc_next = (DOUBLE != 0) ? crc32_word(crc_lo, word_hi) : crc_lo;

    assign out_valid = out_busy;
    assign out_end = idx == ((DOUBLE != 0) ? 8'd254 : 8'd255);
    generate
        if (DOUBLE != 0) begin : g_pairs
            assign out_word = {(idx == 8'd254) ? ~crc_lo : word_hi, word_lo};
        end else begin : g_words
            assign out_word = word_lo;
        end
    endgenerate

endmodule

`default_nettype wire
