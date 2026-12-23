// SPDX-License-Identifier: Apache-2.0
//
// What rtl/word_packer.v must send, worked out the slow way for the simulator: the choice of the
// protocol crate's `packed::WordEncoder`, a word at a time, sample by sample, with a word that
// begins a block (`cut`). sim/word_packer_tb.v calls push() for each word taken, drop() for each
// one dropped and finish() at the end, and compares the packer's words with `ring`, bit for bit.
// Not for the FPGA. For runs without a cut, sim/check_words.sh asks `WordEncoder` itself as well.

`timescale 1ns / 1ps
`default_nettype none

module word_encoder_model;
    parameter WIDTH = 0;                // the blocks' code: 0 for 8 lanes, 1 for 16, 2 for 32, 3 for 4
    parameter FLUSH_BITS = 12;

    localparam BITS = WIDTH == 3 ? 4 : WIDTH == 0 ? 8 : WIDTH == 1 ? 16 : 32;
    localparam K = 32 / BITS;
    localparam TOKEN = BITS == 32 ? 2 : 1;
    localparam [63:0] LONGEST = BITS == 32 ? 64'h1_0000_0000 : 64'd1 << (32 - BITS);

    reg [31:0] ring [0:64*256-1];       // the last 64 blocks
    integer    sent = 0;                // blocks made

    integer    words = 0;               // in the block in work
    reg [63:0] first = 64'd0;
    reg [63:0] began = 64'd0;
    reg        dropped = 1'b0;
    reg        trigger = 1'b0;
    reg        plain_live = 1'b1;
    reg        overflowed = 1'b0;
    reg [31:0] plain [0:249];
    reg [31:0] runs [0:249];
    integer    run_words = 0;
    reg        run_is = 1'b0;           // a run is growing: its value and length
    reg [31:0] run_value = 32'd0;
    reg [63:0] run_count = 64'd0;

    // what the cuts met, for the testbench to say
    integer    cuts = 0;                // words taken with a cut
    integer    cuts_empty = 0;          // with nothing in work
    integer    cuts_full = 0;           // with exactly 250 words in work, as runs
    integer    cuts_late = 0;           // when the block in work was due by time anyway
    integer    cuts_busy = 0;           // on a word of three changes or more
    reg [250:0] cut_after = 251'd0;     // [n]: with n words in work

    function [31:0] sample(input [31:0] word, input integer place);
        sample = BITS == 32 ? word : (word >> (BITS * place)) & ((32'd1 << BITS) - 32'd1);
    endfunction

    function [31:0] crc_of(input [31:0] before, input [31:0] word);
        integer at;
        begin
            crc_of = before;
            for (at = 0; at < 32; at = at + 1)
                crc_of = (crc_of >> 1) ^ (crc_of[0] ^ word[at] ? 32'hEDB8_8320 : 32'd0);
        end
    endfunction

    task token(input [31:0] value, input [63:0] count);
        begin
            if (BITS == 32) begin
                runs[run_words] = value;
                runs[run_words + 1] = count - 64'd1;
            end else begin
                runs[run_words] = value | ((count - 64'd1) << BITS);
            end
            run_words = run_words + TOKEN;
        end
    endtask

    task send(input last);
        integer at, base;
        reg     as_plain;
        reg [31:0] crc;
        begin
            as_plain = plain_live && overflowed;
            if (!as_plain && run_is) token(run_value, run_count);
            base = (sent % 64) * 256;
            for (at = 0; at < 256; at = at + 1) ring[base + at] = 32'd0;
            ring[base] = 32'h4C50_0100 | WIDTH | (as_plain ? 0 : 4) | (last ? 8 : 0)
                         | (dropped ? 16 : 0) | (trigger ? 32 : 0);
            ring[base + 1] = sent;
            ring[base + 2] = first[31:0];
            ring[base + 3] = first[63:32];
            if (as_plain) for (at = 0; at < words; at = at + 1) ring[base + 4 + at] = plain[at];
            else for (at = 0; at < run_words; at = at + 1) ring[base + 4 + at] = runs[at];
            ring[base + 254] = as_plain ? words | ((words * K) << 16) : run_words;
            crc = 32'hFFFF_FFFF;
            for (at = 0; at < 255; at = at + 1) crc = crc_of(crc, ring[base + at]);
            ring[base + 255] = ~crc;
            sent = sent + 1;
            first = first + words * K;
            words = 0;
            dropped = 1'b0;
            trigger = 1'b0;
            plain_live = 1'b1;
            overflowed = 1'b0;
            run_words = 0;
            run_is = 1'b0;
        end
    endtask

    // the word into the runs, if it closes at most two and they and the run it leaves fit
    reg [31:0] close_value [0:8];
    reg [63:0] close_count [0:8];
    task step(input [31:0] word, output fits);
        integer closes, place;
        reg [31:0] value;
        reg [63:0] count;
        begin
            closes = 0;
            value = run_is ? run_value : sample(word, 0);
            count = run_is ? run_count : 64'd0;
            if (run_is && sample(word, 0) == value && count > LONGEST - K) begin
                close_value[0] = value;
                close_count[0] = count;
                closes = 1;
                count = 64'd0;
            end
            for (place = 0; place < K; place = place + 1) begin
                if (sample(word, place) != value) begin
                    close_value[closes] = value;
                    close_count[closes] = count;
                    closes = closes + 1;
                    value = sample(word, place);
                    count = 64'd0;
                end
                count = count + 64'd1;
            end
            fits = closes <= 2 && run_words + (closes + 1) * TOKEN <= 250;
            if (fits) begin
                for (place = 0; place < closes; place = place + 1) token(close_value[place], close_count[place]);
                run_is = 1'b1;
                run_value = value;
                run_count = count;
            end
        end
    endtask

    task push(input [31:0] word, input cut, input [63:0] clock);
        reg     fits, due;
        integer place, changes;
        begin
            due = words != 0 && clock - began >= (64'd1 << FLUSH_BITS);
            if (cut) begin
                changes = 0;
                for (place = 1; place < K; place = place + 1)
                    if (sample(word, place) != sample(word, place - 1)) changes = changes + 1;
                cuts = cuts + 1;
                if (words == 0) cuts_empty = cuts_empty + 1;
                if (words == 250) cuts_full = cuts_full + 1;
                if (due) cuts_late = cuts_late + 1;
                if (changes >= 3) cuts_busy = cuts_busy + 1;
                if (words <= 250) cut_after[words] = 1'b1;
            end
            if (due || cut && words != 0) send(1'b0);
            fits = 1'b0;
            if (words != 0 && !plain_live) begin
                step(word, fits);
                if (!fits) send(1'b0);
            end
            if (!fits) begin
                // the word goes into the plain buffer, and into the runs while they hold all
                if (words == 0) begin
                    began = clock;
                    trigger = cut;
                end
                plain[words] = word;
                if (!overflowed) begin
                    step(word, fits);
                    overflowed = !fits;
                end
            end
            words = words + 1;
            if (words == 250) begin
                if (overflowed) send(1'b0);
                else plain_live = 1'b0;
            end
        end
    endtask

    // a word that was not taken: the block in work goes, the next begins later and says so
    task drop;
        begin
            if (words != 0) send(1'b0);
            first = first + K;
            dropped = 1'b1;
        end
    endtask

endmodule

`default_nettype wire
