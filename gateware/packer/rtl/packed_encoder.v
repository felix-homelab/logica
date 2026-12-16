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
// WIDTH is 8, 16 or 32: the channels of a sample.
//
// Simulated, and placed and routed for its size and speed (../fit). It has not run on an
// FPGA, and it takes one sample in a cycle, which is not enough for the analyser's top rates.

`timescale 1ns / 1ps
`default_nettype none

module packed_encoder #(
    parameter WIDTH = 16
) (
    input  wire             clk,
    input  wire             rst,

    // samples, one in each cycle in which in_valid and in_ready are high
    input  wire             in_valid,
    input  wire [WIDTH-1:0] in_sample,
    output wire             in_ready,

    // commands, taken in a cycle in which cmd_ready is high; no sample is taken with one.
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

    // the blocks, word by word; out_end marks a block's last word
    output wire             out_valid,
    output wire [31:0]      out_word,
    output wire             out_end,
    input  wire             out_ready
);

    localparam PAYLOAD = 250;                          // words of samples in a block
    localparam PER_WORD = 32 / WIDTH;                  // plain samples in a word
    localparam PER_WORD_LOG2 = (WIDTH == 8) ? 2 : (WIDTH == 16) ? 1 : 0;
    localparam CAP = PAYLOAD * PER_WORD;               // plain samples in a block
    localparam TOKEN = (WIDTH == 32) ? 2 : 1;          // words of a run
    localparam COUNT_BITS = (WIDTH == 32) ? 32 : 32 - WIDTH;
    localparam [1:0] WIDTH_CODE = (WIDTH == 8) ? 2'd0 : (WIDTH == 16) ? 2'd1 : 2'd2;

    // Two pairs of buffers, chosen by the top address bit.
    reg [31:0]                 plain_mem [0:511];
    reg [COUNT_BITS+WIDTH-1:0] token_mem [0:511];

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
    reg [63:0]           samples;     // samples in the block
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
    assign cmd_ready = !out_busy && !add_pending;
    assign in_ready = !command && (!out_busy || !near_full);
    wire take = in_valid && in_ready;
    wire take_command = command && cmd_ready;

    wire [7:0] runs_used = run_words + (run_valid ? TOKEN : 0);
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
            samples <= 64'd0;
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
                if ((place & (PER_WORD - 1)) != 0) plain_mem[{fill_set, plain_word}] <= acc;
                send(1'b1, last, (place + PER_WORD - 1) >> PER_WORD_LOG2, {6'd0, place});
            end else begin
                if (run_valid) token_mem[{fill_set, token_entry}] <= {run_count, run_value};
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

    // Adds the sample to the runs; `fits` has said that it goes in.
    task add_to_runs;
        begin
            if (same) begin
                run_count <= run_count + 1'b1;
            end else begin
                if (run_valid) begin
                    token_mem[{fill_set, token_entry}] <= {run_count, run_value};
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
            samples <= 64'd0;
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
                crc <= crc32_word(crc, out_word);
                idx <= idx + 8'd1;
                if (idx == 8'd255) out_busy <= 1'b0;
            end

            if (add_pending) begin
                first <= first + add_samples + add_dropped;
                add_pending <= 1'b0;
            end

            // ---- filling ----
            if (take_command) begin
                if (finish) begin
                    send_as_it_is(1'b1);
                    add(samples, 64'd0);
                end else if (drop && drop_count != 64'd0) begin
                    if (samples != 64'd0) send_as_it_is(1'b0);
                    add(samples, drop_count);
                    dropped <= 1'b1;
                end else if (skip && !drop && drop_count != 64'd0) begin
                    if (samples != 64'd0) send_as_it_is(1'b0);
                    add(samples, drop_count);
                end else if (trigger && !drop && !skip) begin
                    if (samples != 64'd0) begin
                        send_as_it_is(1'b0);
                        add(samples, 64'd0);
                    end
                    marked <= 1'b1;  // after send's, so that it holds for the next block
                end else if (flush && !drop && !skip && !trigger && samples != 64'd0) begin
                    send_as_it_is(1'b0);
                    add(samples, 64'd0);
                end
            end else if (take && plain_live) begin
                if (word_fills) begin
                    plain_mem[{fill_set, plain_word}] <= acc_next;
                    acc <= 32'd0;
                end else begin
                    acc <= acc_next;
                end
                if (!overflowed) begin
                    if (fits) add_to_runs;
                    else overflowed <= 1'b1;
                end
                samples <= samples + 64'd1;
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
                    samples <= samples + 64'd1;
                end else begin
                    // the runs are full: the block goes, and this sample starts the next
                    token_mem[{fill_set, token_entry}] <= {run_count, run_value};
                    send(1'b0, 1'b0, runs_used, 16'd0);
                    add(samples, 64'd0);
                    samples <= 64'd1;
                    run_valid <= 1'b1;
                    run_value <= in_sample;
                    run_count <= {COUNT_BITS{1'b0}};
                    if (PER_WORD == 1) plain_mem[{!fill_set, 8'd0}] <= {{(32 - WIDTH) {1'b0}}, in_sample};
                    else acc <= {{(32 - WIDTH) {1'b0}}, in_sample};
                end
            end
        end
    end

    // ---- the words of the block being sent ----
    // The buffers are read one cycle ahead, for the word that is due next.
    wire [7:0] idx_next = (out_valid && out_ready) ? idx + 8'd1 : idx;
    wire [7:0] payload_next = idx_next - 8'd4;
    wire [7:0] payload_at = idx - 8'd4;
    wire [7:0] token_next = payload_next / TOKEN;
    reg [31:0]                 plain_read;
    reg [COUNT_BITS+WIDTH-1:0] token_read;
    always @(posedge clk) begin
        plain_read <= plain_mem[{o_set, payload_next}];
        token_read <= token_mem[{o_set, token_next}];
    end

    wire [31:0] token_word;
    generate
        if (TOKEN == 2) begin : g_two_words
            assign token_word = payload_at[0] ? token_read[63:32] : token_read[31:0];
        end else begin : g_one_word
            assign token_word = token_read;
        end
    endgenerate

    reg [31:0] word;
    always @* begin
        case (idx)
            8'd0: word = {16'h4C50, 8'd1, o_flags};
            8'd1: word = o_sequence;
            8'd2: word = o_first[31:0];
            8'd3: word = o_first[63:32];
            8'd254: word = {o_plain_samples, 8'd0, o_used};
            8'd255: word = ~crc;
            default: word = (payload_at < o_used) ? (o_plain ? plain_read : token_word) : 32'd0;
        endcase
    end

    assign out_valid = out_busy;
    assign out_word = word;
    assign out_end = idx == 8'd255;

endmodule

`default_nettype wire
