// SPDX-License-Identifier: Apache-2.0
//
// The packer at a word a clock (README.md, "At a word a clock"): the samples of a capture come
// in as whole 32-bit words of K = 32 / bits samples (K = 8, 4, 2, 1 for 4, 8, 16, 32 lanes), the
// first in the lowest bits, up to one a clock of the word clock (125 MHz: 500 MB/s), and whole
// blocks of the packed stream go out (devices/fnirsi-dla/docs/packed-stream.md), up to a word a
// clock, into a FIFO that has said it has room for a block. It decides as the protocol crate's
// reference `packed::WordEncoder` does, block for block and bit for bit:
//
// - Each block fills two buffers at once, the words as they come (plain) and the same samples as
//   run tokens. When the plain buffer is full (250 words) with the runs beside it, the block goes
//   on as runs until those are full; otherwise it goes plain. A block never holds fewer samples
//   than a plain one and never costs more than the six words around the samples.
// - A word closes at most two tokens: runs are found across words (the first sample against the
//   last of the word before) and within them (each sample against the one before). A word that
//   would close three or more does not go into the runs: the block becomes plain, or, once it is
//   runs only, goes out and the word begins the next one. So does a word that finds the runs
//   full; a block holds whole words.
// - A run that holds more than the longest a token holds less K is cut at the start of a word
//   (its token written, the run going on as a new one), unless the word's first sample cuts it.
// - A block whose first word came 2^FLUSH_BITS clocks ago or more goes out before the next word,
//   which begins a new one: a signal that stands still has its blocks out within about 1 ms.
// - A word that comes with `in_cut` begins a block, whatever the block in work holds: that one
//   goes out first, by the way of the flush, and the new one carries flag bit 5. It is for the
//   word whose first sample the trigger fired on: samples are moved so that this one is a word's
//   first before they come here. Nothing in work: no empty block goes out. If the word is dropped
//   (below), its mark goes with it: no later sample is said to be the trigger's.
//
// The blocks: two slots, each a plain buffer (250 words) and the runs (in two banks of even and
// odd words, so that a clock writes two tokens), in block RAM. A block that ends is handed to the
// sender, which writes its 256 words out (header, number, the first sample's index, the payload,
// the count, the CRC-32 worked out on the way) once the FIFO has room for all of it, and the
// next block fills the other slot. A FIFO never drops a word of a block, so every block number
// arrives. When a word needs a new block and both slots are taken (the sender is still writing
// the one before, or the FIFO has no room), the word is dropped and counted, and so is every word
// after it until a slot is free; the next block says so (flag bit 4) and its first sample's index
// is that many samples further on. Drops therefore come between whole blocks: never a block cut
// short, never a wrong sample.
//
// `active` high: the capture runs and words may come. It rising begins a capture: the block
// number and the index at 0, the width (`width`, the blocks' code: 0 for 8 lanes, 1 for 16, 2 for
// 32, 3 for 4) taken for it. Once it has been low for 16 clocks (every word on its way has come)
// the block in work goes out as the capture's last (flag bit 3), an empty block of runs if none is
// in work, and `done` rises once it is written: nothing of the capture is left here.

`default_nettype none

module word_packer #(
    parameter FLUSH_BITS = 17       // a block goes out 2^FLUSH_BITS clocks after its first word
) (
    input  wire        clk,
    input  wire        active,
    input  wire [1:0]  width,
    input  wire        in_valid,
    input  wire [31:0] in_word,
    input  wire        in_cut,      // with in_valid: the word begins a block (above)
    output reg         out_valid = 1'b0,
    output reg  [31:0] out_word = 32'd0,
    input  wire        out_room,    // the FIFO has room for a whole block (256 words, and some)
    output reg         done = 1'b1,
    output reg  [31:0] lost = 32'd0 // words dropped since the design was loaded
);

    localparam [1:0] W8 = 2'd0, W16 = 2'd1, W32 = 2'd2, W4 = 2'd3;
    localparam [7:0] PAYLOAD_WORDS = 8'd250;

    // ---- the capture: its width, and when it begins and ends ----
    reg        active_was = 1'b0;
    reg [1:0]  wd = W8;                 // the capture's width
    reg [4:0]  quiet = 5'd0;            // clocks `active` has been low, to 16
    reg        finish_owed = 1'b0;
    reg        finished = 1'b1;
    wire       begin_capture = active && !active_was;
    always @(posedge clk) begin
        active_was <= active;
        if (begin_capture) wd <= width;
        if (active) quiet <= 5'd0;
        else if (quiet != 5'd16) quiet <= quiet + 5'd1;
    end

    // K and the token's words, for the capture's width
    wire [3:0]  k = wd == W4 ? 4'd8 : wd == W8 ? 4'd4 : wd == W16 ? 4'd2 : 4'd1;
    // The same for the stages after the first, decoded into registers: the way from `wd` into the
    // decision was the longest of the design. They follow `wd` by a clock, and the first word of a
    // capture is in stage 2 two clocks after it came.
    reg         two_word_tokens = 1'b0;
    reg [3:0]   k_now = 4'd4;
    reg [7:0]   tw = 8'd1;                  // the words of a token
    reg [7:0]   most4 = 8'd246, most5 = 8'd245;     // the runs' words that leave room for 4, 5 tokens
    // a run that holds more than this, and goes on for a word, holds more than the longest token
    // less K after it: 2^28, 2^24, 2^16, 2^32 less 2 K
    reg [32:0]  long_next = 33'h0_00FF_FFF8;
    always @(posedge clk) begin
        two_word_tokens <= wd == W32;
        k_now <= k;
        tw <= wd == W32 ? 8'd2 : 8'd1;
        most4 <= wd == W32 ? PAYLOAD_WORDS - 8'd8 : PAYLOAD_WORDS - 8'd4;
        most5 <= wd == W32 ? PAYLOAD_WORDS - 8'd10 : PAYLOAD_WORDS - 8'd5;
        long_next <= wd == W4 ? 33'h0_0FFF_FFF0 : wd == W8 ? 33'h0_00FF_FFF8
                   : wd == W16 ? 33'h0_0000_FFFC : 33'h0_FFFF_FFFE;
    end

    // sample p of a word, at the capture's width (the bits above it 0)
    function [31:0] sample_at(input [31:0] w, input [1:0] wid, input [2:0] p);
        case (wid)
            W4: sample_at = {28'd0, w[4*p +: 4]};
            W8: sample_at = {24'd0, w[8*p[1:0] +: 8]};
            W16: sample_at = {16'd0, p[0] ? w[31:16] : w[15:0]};
            default: sample_at = w;
        endcase
    endfunction

    // =====================================================================================
    // Stage 1a: where the word's samples change, from the word alone and the word before
    // =====================================================================================
    reg        a_valid = 1'b0;
    reg        a_cut = 1'b0;
    reg [31:0] a_word = 32'd0;
    reg [7:1]  a_changes = 7'd0;        // bit p: sample p differs from sample p - 1
    reg        a_b0 = 1'b0;             // sample 0 differs from the last of the word before
    reg [31:0] prev_last = 32'd0;
    reg [7:1]  changes;
    integer i;
    always @* begin
        changes = 7'd0;
        for (i = 1; i < 8; i = i + 1)
            case (wd)
                W4: changes[i] = in_word[4*i +: 4] != in_word[4*(i-1) +: 4];
                W8: changes[i] = i < 4 && in_word[8*(i%4) +: 8] != in_word[8*((i-1)%4) +: 8];
                W16: changes[i] = i == 1 && in_word[31:16] != in_word[15:0];
                default: changes[i] = 1'b0;
            endcase
    end
    always @(posedge clk) begin
        a_valid <= in_valid && active;
        if (in_valid) begin
            a_word <= in_word;
            a_cut <= in_cut;
            a_changes <= changes;
            a_b0 <= sample_at(in_word, wd, 3'd0) != prev_last;
            prev_last <= sample_at(in_word, wd, k[2:0] - 3'd1);
        end
    end

    // =====================================================================================
    // Stage 1b: the first two changes, the last, how many (3 for three or more), the values
    // =====================================================================================
    reg        b_valid = 1'b0;
    reg        b_cut = 1'b0;
    reg [31:0] b_word = 32'd0;
    reg [31:0] b_s0 = 32'd0;
    reg        b_b0 = 1'b0;
    reg [1:0]  b_n = 2'd0;
    reg [2:0]  b_q0 = 3'd0, b_q1 = 3'd0, b_ql = 3'd0;
    reg [31:0] b_v0 = 32'd0, b_v1 = 32'd0, b_vl = 32'd0;   // samples at q0, q1, and the last
    reg [2:0]  q0, q1, ql;
    reg [1:0]  n;
    always @* begin
        q0 = 3'd0;
        q1 = 3'd0;
        ql = 3'd0;
        n = 2'd0;
        for (i = 1; i < 8; i = i + 1)
            if (a_changes[i]) begin
                if (n == 2'd0) q0 = i;
                if (n == 2'd1) q1 = i;
                ql = i;
                if (n != 2'd3) n = n + 2'd1;
            end
    end
    always @(posedge clk) begin
        b_valid <= a_valid;
        b_word <= a_word;
        b_cut <= a_cut;
        b_s0 <= sample_at(a_word, wd, 3'd0);
        b_b0 <= a_b0;
        b_n <= n;
        b_q0 <= q0;
        b_q1 <= q1;
        b_ql <= ql;
        b_v0 <= sample_at(a_word, wd, q0);
        b_v1 <= sample_at(a_word, wd, q1);
        b_vl <= sample_at(a_word, wd, k[2:0] - 3'd1);
    end

    // =====================================================================================
    // Stage 2: the block in work decides
    // =====================================================================================
    reg        in_block = 1'b0;         // a block holds a word
    reg        plain_live = 1'b1;
    reg        overflowed = 1'b0;
    reg [7:0]  pos = 8'd0;              // words in the plain buffer
    reg [31:0] run_v = 32'd0;
    reg [32:0] run_c = 33'd0;
    reg        run_long = 1'b0;         // run_c is more than the longest token less K
    reg [7:0]  run_words = 8'd0;
    reg [3:1]  room = 3'b111;           // room[j]: j more tokens fit after run_words
    reg [FLUSH_BITS:0] age = {(FLUSH_BITS+1){1'b0}};
    reg [63:0] next_index = 64'd0;      // the index of the next word's first sample
    reg [63:0] block_first = 64'd0;
    reg        block_dropped = 1'b0;
    reg        block_trigger = 1'b0;    // the block in work began with a word that came with a cut
    reg        drop_owed = 1'b0;        // words were dropped since the last block began
    reg        fill = 1'b0;             // the slot the block in work fills
    reg [1:0]  slot_full = 2'b00;       // handed to the sender, not yet written out
    wire [1:0] slot_freed;              // the sender's, below

    // per slot, what the sender needs that is not in the RAM
    reg        m_plain [0:1];
    reg        m_last [0:1];
    reg        m_dropped [0:1];
    reg        m_trigger [0:1];
    reg [7:0]  m_used [0:1];            // the words of the payload
    reg [7:0]  m_run_words [0:1];       // runs: the tokens in the RAM; the last run's after them
    reg        m_tail [0:1];            // runs: a last run's token follows them
    reg [31:0] m_tail0 [0:1], m_tail1 [0:1];
    reg [15:0] m_samples [0:1];         // plain: the samples
    reg [63:0] m_first [0:1];
    initial begin
        m_plain[0] = 1'b0; m_plain[1] = 1'b0; m_last[0] = 1'b0; m_last[1] = 1'b0;
        m_dropped[0] = 1'b0; m_dropped[1] = 1'b0; m_trigger[0] = 1'b0; m_trigger[1] = 1'b0;
        m_used[0] = 8'd0; m_used[1] = 8'd0;
        m_run_words[0] = 8'd0; m_run_words[1] = 8'd0; m_tail[0] = 1'b0; m_tail[1] = 1'b0;
        m_tail0[0] = 32'd0; m_tail0[1] = 32'd0; m_tail1[0] = 32'd0; m_tail1[1] = 32'd0;
        m_samples[0] = 16'd0; m_samples[1] = 16'd0; m_first[0] = 64'd0; m_first[1] = 64'd0;
    end

    // the word as a continuation of the block in work: a leading token (run_v, run_c) when its
    // first sample changes or the run is long, then the changes inside it
    wire        lead = b_b0 || run_long;
    wire [2:0]  n_cont = lead ? {1'b0, b_n} + 3'd1 : {1'b0, b_n};
    wire        fits_cont = n_cont <= 3'd2
                            && (n_cont == 3'd0 ? room[1] : n_cont == 3'd1 ? room[2] : room[3]);
    // the word as a block's first: the changes inside it only, and the buffer is empty
    wire        fits_fresh = b_n <= 2'd1 || b_n == 2'd2;

    wire        flush_due = age[FLUSH_BITS];
    wire        word_here = b_valid;
    wire        cont = in_block && !flush_due && !b_cut;
    wire        case_plain = word_here && cont && plain_live;          // A: the plain buffer counts
    wire        case_runs = word_here && cont && !plain_live && fits_cont;  // B: runs only, it fits
    wire        needs_block = word_here && !case_plain && !case_runs;  // C: the word begins a block
    wire        plain_full = case_plain && pos == PAYLOAD_WORDS - 8'd1;
    wire        overflow_now = case_plain && !overflowed && !fits_cont;
    // a send: before the word (C with a block in work), after it (A, the plain buffer full and
    // the runs not beside it), or the capture's last
    wire        send_before = needs_block && in_block;
    wire        send_after = plain_full && (overflowed || overflow_now);
    wire        finish_now = finish_owed && !word_here && (in_block || !slot_full[fill]);
    wire        send = send_before || send_after || finish_now;
    // the slot a new block fills: the other one when the block in work goes before the word
    wire        target = in_block ? !fill : fill;
    wire        new_block = needs_block && !slot_full[target];
    wire        drop_word = needs_block && slot_full[target];
    // the runs advance with the word: as a continuation, or as a new block's first
    wire        runs_cont = case_runs || case_plain && !overflowed && fits_cont;
    wire        runs_fresh = new_block && fits_fresh;

    // the block that goes: plain or runs, its payload, its last run's token
    wire        send_plain = in_block && plain_live && (overflowed || overflow_now && send_after);
    wire [7:0]  send_pos = send_after ? PAYLOAD_WORDS : pos;
    wire        has_run = in_block && !send_plain;
    wire [32:0] run_less_one = run_c - 33'd1;
    wire [31:0] tail0 = wd == W4 ? {run_less_one[27:0], run_v[3:0]}
                      : wd == W8 ? {run_less_one[23:0], run_v[7:0]}
                      : wd == W16 ? {run_less_one[15:0], run_v[15:0]} : run_v;
    wire [31:0] tail1 = run_less_one[31:0];

    // what goes to the RAM a clock later (stage 3)
    reg        w_plain = 1'b0;
    reg [8:0]  w_plain_at = 9'd0;
    reg [31:0] w_plain_word = 32'd0;
    reg [1:0]  w_tokens = 2'd0;         // tokens to write: 0, 1 or 2
    reg        w_slot = 1'b0;
    reg [7:0]  w_at = 8'd0;             // the runs' word the first goes to
    reg [31:0] w_v1 = 32'd0, w_v2 = 32'd0;
    reg [32:0] w_c1 = 33'd0;            // the first's count: w_c1 + w_c1_add
    reg [2:0]  w_c1_add = 3'd0;
    reg [3:0]  w_c2 = 4'd0;

    // the word's tokens and the run it leaves, as a continuation (lead or not) or as a first. What
    // is chosen by `needs_block`, which comes late, is worked out for both beforehand.
    wire [7:0]  words_n = b_n == 2'd0 ? 8'd0 : b_n == 2'd1 ? tw : {tw[6:0], 1'b0};
    wire [7:0]  words_lead = b_n == 2'd0 ? tw : {tw[6:0], 1'b0};    // a leading token and b_n more
    wire [7:0]  run_words_cont = run_words + (lead ? words_lead : words_n);
    wire [32:0] run_c_on = run_c + {29'd0, k_now};
    wire        long_on = run_c > long_next;        // run_c_on is more than the longest less K
    wire        room4 = run_words <= most4;
    wire        room5 = run_words <= most5;
    wire [3:1]  room_cont = n_cont == 3'd0 ? room
                          : n_cont == 3'd1 ? {room4, room[3:2]} : {room5, room4, room[3]};
    reg [31:0] t1v, t2v, nv;
    reg [32:0] t1c, nc;
    reg [2:0]  t1c_add;
    reg [3:0]  t2c;
    reg [1:0]  nt;
    reg        goes_on;                 // the run so far takes the whole word
    always @* begin
        goes_on = !needs_block && !lead && b_n == 2'd0;
        if (needs_block || !lead) begin
            // the run so far (none for a first word) goes on to the first change
            t1v = needs_block ? b_s0 : run_v;
            t1c = needs_block ? 33'd0 : run_c;
            t1c_add = b_q0;
            t2v = b_v0;
            t2c = {1'b0, b_q1} - {1'b0, b_q0};
            nt = b_n;
        end else begin
            // the run so far is a token as it is; then the run that began the word
            t1v = run_v;
            t1c = run_c;
            t1c_add = 3'd0;
            t2v = b_s0;                 // run_v too, when the run is cut for its length alone
            t2c = {1'b0, b_q0};
            nt = b_n + 2'd1;
        end
        nv = b_vl;                      // without a change in the word all its samples are this
        nc = goes_on ? run_c_on : {29'd0, k_now} - {30'd0, b_n == 2'd0 ? 3'd0 : b_ql};
    end

    always @(posedge clk) begin
        w_plain <= 1'b0;
        w_tokens <= 2'd0;
        if (begin_capture) begin
            // a new capture's blocks fill slot 0 first, as the sender takes them
            fill <= 1'b0;
            in_block <= 1'b0;
            next_index <= 64'd0;
            drop_owed <= 1'b0;
            finish_owed <= 1'b0;
            finished <= 1'b0;
            age <= {(FLUSH_BITS+1){1'b0}};
        end else begin
            if (!active && quiet == 5'd15 && !finished) finish_owed <= 1'b1;
            if (in_block && !flush_due) age <= age + 1'b1;
            if (word_here) next_index <= next_index + {60'd0, k_now};

            // the block that goes, to the sender
            if (send) begin
                slot_full[fill] <= 1'b1;
                m_plain[fill] <= send_plain;
                m_last[fill] <= finish_now;
                m_dropped[fill] <= in_block ? block_dropped : drop_owed;
                m_trigger[fill] <= in_block && block_trigger;
                m_first[fill] <= in_block ? block_first : next_index;
                // an empty last block holds nothing, whatever the block before left here
                m_used[fill] <= !in_block ? 8'd0 : send_plain ? send_pos : run_words + (has_run ? tw : 8'd0);
                m_run_words[fill] <= in_block ? run_words : 8'd0;
                m_tail[fill] <= has_run;
                m_tail0[fill] <= tail0;
                m_tail1[fill] <= tail1;
                m_samples[fill] <= {8'd0, send_pos} << (wd == W4 ? 3 : wd == W8 ? 2 : wd == W16 ? 1 : 0);
                fill <= !fill;
                in_block <= 1'b0;
                if (finish_now) begin
                    finish_owed <= 1'b0;
                    finished <= 1'b1;
                    drop_owed <= 1'b0;
                end
            end

            if (case_plain || case_runs) begin
                // the word goes into the block in work
                if (case_plain) begin
                    w_plain <= 1'b1;
                    w_plain_at <= {fill, pos};
                    w_plain_word <= b_word;
                    pos <= pos + 8'd1;
                    if (overflow_now) overflowed <= 1'b1;
                    if (plain_full && !(overflowed || overflow_now)) plain_live <= 1'b0;
                end
            end else if (new_block) begin
                in_block <= 1'b1;
                plain_live <= 1'b1;
                overflowed <= !fits_fresh;
                pos <= 8'd1;
                run_words <= 8'd0;
                age <= {(FLUSH_BITS+1){1'b0}} + 1'b1;
                block_first <= next_index;
                block_dropped <= drop_owed;
                block_trigger <= b_cut;
                drop_owed <= 1'b0;
                w_plain <= 1'b1;
                w_plain_at <= {target, 8'd0};
                w_plain_word <= b_word;
            end else if (drop_word) begin
                drop_owed <= 1'b1;
                lost <= lost + 32'd1;
            end
            if (send_after) in_block <= 1'b0;

            // the runs
            if (runs_cont || runs_fresh) begin
                run_v <= nv;
                run_c <= nc;
                run_long <= goes_on && long_on;
                w_tokens <= nt;
                w_slot <= needs_block ? target : fill;
                w_at <= needs_block ? 8'd0 : run_words;
                w_v1 <= t1v;
                w_c1 <= t1c;
                w_c1_add <= t1c_add;
                w_v2 <= t2v;
                w_c2 <= t2c;
                run_words <= needs_block ? words_n : run_words_cont;
                room <= needs_block ? 3'b111 : room_cont;   // a first word's 2 tokens leave plenty
            end
        end
        // the sender's: a slot written out is free again
        if (slot_freed[0]) slot_full[0] <= 1'b0;
        if (slot_freed[1]) slot_full[1] <= 1'b0;
    end

    // =====================================================================================
    // Stage 3: into the RAMs
    // =====================================================================================
    reg [31:0] plain_ram [0:511];       // {slot, word}
    reg [31:0] even_ram [0:255];        // the runs' words 0, 2, 4 ...: {slot, word / 2}
    reg [31:0] odd_ram [0:255];         // 1, 3, 5 ...

    function [31:0] token(input [31:0] v, input [32:0] c, input [1:0] wid);
        reg [32:0] less;
        begin
            less = c - 33'd1;
            case (wid)
                W4: token = {less[27:0], v[3:0]};
                W8: token = {less[23:0], v[7:0]};
                W16: token = {less[15:0], v[15:0]};
                default: token = v;
            endcase
        end
    endfunction

    wire [32:0] c1 = w_c1 + {30'd0, w_c1_add};
    wire [31:0] word1 = token(w_v1, c1, wd);
    wire [32:0] c1_less = c1 - 33'd1;
    // the second word: the first's count at 32 lanes, else the second token
    wire [31:0] word2 = two_word_tokens ? c1_less[31:0] : token(w_v2, {29'd0, w_c2}, wd);
    wire        two_words = w_tokens == 2'd2 || w_tokens == 2'd1 && two_word_tokens;
    wire [7:0]  at2 = w_at + 8'd1;
    always @(posedge clk) begin
        if (w_plain) plain_ram[w_plain_at] <= w_plain_word;
        if (w_tokens != 2'd0) begin
            // the first at w_at, the second at w_at + 1, in the other bank
            if (w_at[0]) begin
                odd_ram[{w_slot, w_at[7:1]}] <= word1;
                if (two_words) even_ram[{w_slot, at2[7:1]}] <= word2;
            end else begin
                even_ram[{w_slot, w_at[7:1]}] <= word1;
                if (two_words) odd_ram[{w_slot, w_at[7:1]}] <= word2;
            end
        end
    end

    // =====================================================================================
    // The sender: a block's 256 words, a clock each, once the FIFO has room for them all
    // =====================================================================================
    reg        e_busy = 1'b0;
    reg        e_slot = 1'b0;           // the slot it writes out
    reg        emit = 1'b0;             // the slot it takes next: they go in turn
    reg [7:0]  e_at = 8'd0;
    reg [31:0] number = 32'd0;
    reg [1:0]  freed = 2'b00;
    assign slot_freed = freed;
    // reading
    reg [31:0] q_plain = 32'd0, q_even = 32'd0, q_odd = 32'd0;
    wire [7:0] e_payload = e_at - 8'd4;
    reg        e1_valid = 1'b0;
    reg [7:0]  e1_at = 8'd0;
    reg        e1_slot = 1'b0;
    // What the word at e1_at is, decided a clock before it is put together: one of these, or 0.
    reg        e1_first_low = 1'b0, e1_first_high = 1'b0, e1_head = 1'b0, e1_number = 1'b0;
    reg        e1_count = 1'b0, e1_samples = 1'b0, e1_even = 1'b0, e1_odd = 1'b0;
    reg        e1_tail0 = 1'b0, e1_tail1 = 1'b0;
    wire       e_in_payload = e_at >= 8'd4 && e_at < 8'd254;
    wire       e_runs = e_in_payload && !m_plain[e_slot];
    wire       e_token = e_runs && e_payload < m_run_words[e_slot];
    always @(posedge clk) begin
        freed <= 2'b00;
        if (begin_capture) number <= 32'd0;
        if (!e_busy) begin
            if (slot_full[emit] && !freed[emit] && out_room) begin
                e_busy <= 1'b1;
                e_slot <= emit;
                e_at <= 8'd0;
            end
        end else begin
            e_at <= e_at + 8'd1;
            if (e_at == 8'd255) begin
                e_busy <= 1'b0;
                freed[e_slot] <= 1'b1;
                emit <= !emit;
                number <= number + 32'd1;
            end
        end
        q_plain <= plain_ram[{e_slot, e_payload}];
        q_even <= even_ram[{e_slot, e_payload[7:1]}];
        q_odd <= odd_ram[{e_slot, e_payload[7:1]}];
        e1_valid <= e_busy;
        e1_at <= e_at;
        e1_slot <= e_slot;
        e1_head <= e_at == 8'd0;
        e1_number <= e_at == 8'd1;
        e1_first_low <= e_at == 8'd2;
        e1_first_high <= e_at == 8'd3;
        e1_count <= e_at == 8'd254;
        e1_samples <= e_in_payload && m_plain[e_slot] && e_payload < m_used[e_slot];
        e1_even <= e_token && !e_payload[0];
        e1_odd <= e_token && e_payload[0];
        e1_tail0 <= e_runs && m_tail[e_slot] && e_payload == m_run_words[e_slot];
        e1_tail1 <= e_runs && m_tail[e_slot] && two_word_tokens
                    && e_payload == m_run_words[e_slot] + 8'd1;
        if (begin_capture) begin
            emit <= 1'b0;
        end
    end

    // the word at e1_at (the checksum's place 0 here)
    wire [31:0] head = {16'h4C50, 8'd1, 2'b00, m_trigger[e1_slot], m_dropped[e1_slot],
                        m_last[e1_slot], !m_plain[e1_slot], wd};
    wire [31:0] count = {m_plain[e1_slot] ? m_samples[e1_slot] : 16'd0, 8'd0, m_used[e1_slot]};
    wire [31:0] e1_word = {32{e1_head}} & head
                        | {32{e1_number}} & number
                        | {32{e1_first_low}} & m_first[e1_slot][31:0]
                        | {32{e1_first_high}} & m_first[e1_slot][63:32]
                        | {32{e1_count}} & count
                        | {32{e1_samples}} & q_plain
                        | {32{e1_even}} & q_even
                        | {32{e1_odd}} & q_odd
                        | {32{e1_tail0}} & m_tail0[e1_slot]
                        | {32{e1_tail1}} & m_tail1[e1_slot];

    function [31:0] crc32_word(input [31:0] before, input [31:0] w);
        integer bit;
        reg [31:0] value;
        begin
            value = before ^ w;     // the bytes go in lowest first, as do their bits
            for (bit = 0; bit < 32; bit = bit + 1)
                value = value[0] ? (value >> 1) ^ 32'hEDB8_8320 : value >> 1;
            crc32_word = value;
        end
    endfunction

    reg        e2_valid = 1'b0;
    reg [7:0]  e2_at = 8'd0;
    reg [31:0] e2_word = 32'd0;
    reg [31:0] crc = 32'hFFFF_FFFF;
    always @(posedge clk) begin
        e2_valid <= e1_valid;
        e2_at <= e1_at;
        e2_word <= e1_word;
        out_valid <= e2_valid;
        out_word <= e2_at == 8'd255 ? ~crc : e2_word;
        if (e2_valid) crc <= crc32_word(e2_at == 8'd0 ? 32'hFFFF_FFFF : crc, e2_word);
    end

    // ---- done: the capture's last block is written, nothing is in work or on its way ----
    always @(posedge clk) begin
        if (begin_capture || active) done <= 1'b0;
        else if (finished && slot_full == 2'b00 && !e_busy && !e1_valid && !e2_valid && !out_valid)
            done <= 1'b1;
    end

endmodule

`default_nettype wire
