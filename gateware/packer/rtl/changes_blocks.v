// SPDX-License-Identifier: Apache-2.0
//
// Decides which words make a block of changes and writes the block into a slot; the slots' RAMs and the
// sender are wide_packer.v's (README.md, "128 bits a clock").
//
// This is changes_packer.v without its RAMs and its sender, with 2^SLOT_BITS slots in place of two and
// nothing else changed, so its blocks are the same. changes_packer.v stays as it is beside it, so that
// the designs that have it build to the same bitstream (a build from shared parts did not, 483 beside
// 482). A change to one of the two is a change to both; check_changes.sh runs both against the same
// reference.
//
// It decides as the protocol crate's `packed::ChangesEncoder` does, bit for bit:
//
// - A word's change is each of its samples xor the one before it. Each block keeps its first 250
//   words as they are, and beside them the changes after its first word, in groups of 4 bits: the
//   gap since the last change, what changed, the changed groups.
// - After 250 words the block goes on as changes if those took fewer than 1,920 groups, else it
//   goes plain. A word with a change then goes in while fewer than 1,984 groups are used. So the
//   room is known from a register before the word comes, and the one adder in the loop is that of
//   the groups used.
// - A block goes out when the next word does not go into it.
// - A block whose first word came with `in_easy` goes plain from `easy_from` times 128 groups already
//   (15, or an `in_easy` that stays low: only from the 1,920 as every block): while the link keeps up a
//   plain block is the cheaper one for the computer (README.md, "Plain while the link keeps up").
//   `in_easy` counts at a block's first word only; `easy_from` stands still while `active` is high.
//
// The way of a word: s1 its change; s2 which groups changed, and whether it is one of the last two
// changes; s3 how many groups it takes; the decision; then the groups are written: they are led to
// their places in 16 groups (two words of the block) by four levels of 2-to-1 switches, each group
// moving by 1, 2, 4 and 8 places as the bits of its place say, collected there, and each word
// written to block RAM once it is full. A word takes at most 12 groups in a clock: a gap of 12
// words or more is written a clock earlier than the rest, when nothing else can be on its way.
// A block's first word is not among them: the sender takes it from the plain buffer.

`default_nettype none

module changes_blocks #(
    parameter FLUSH_BITS = 17,      // a block goes out 2^FLUSH_BITS clocks after its first word; at most 17
    parameter SLOT_BITS = 2         // 2^SLOT_BITS slots of a block
) (
    input  wire        clk,
    input  wire        active,
    input  wire [1:0]  width,       // the blocks' code: 0 for 8 lanes, 1 for 16, 2 for 32, 3 for 4
    input  wire [1:0]  fold,        // with 4 lanes: 1 for 2 sample times in each sample, 2 for 4, else 0
    input  wire        in_valid,
    input  wire [31:0] in_word,
    input  wire        in_cut,      // with in_valid: the word begins a block
    input  wire        in_easy,     // with in_valid: the link keeps up
    input  wire [3:0]  easy_from,   // 128 groups of 4 bits each: what then goes plain (above)
    output reg  [31:0] lost = 32'd0, // words dropped since the design was loaded
    output wire        begin_capture,
    output wire        empty,       // the capture has ended and every block of it has been sent
    // the block's words, to the sender's RAMs: as they came, {slot, place in the payload}
    output reg         plain_put = 1'b0,
    output reg  [SLOT_BITS+7:0] plain_at = {(SLOT_BITS+8){1'b0}},
    output reg  [31:0] plain_word = 32'd0,
    // and as changes: the payload's even and odd words, {slot, place / 2}; word 0 is the plain one
    output wire [1:0]  changes_put,
    output wire [SLOT_BITS+6:0] even_at,
    output wire [SLOT_BITS+6:0] odd_at,
    output wire [31:0] even_word,
    output wire [31:0] odd_word,
    // the slots: `whole` for a clock once all of a block is in the RAMs, `freed` for a clock once it
    // has been sent; what the sender needs that is not in the RAMs stands still from one to the other
    output reg  [(1<<SLOT_BITS)-1:0] whole,
    input  wire [(1<<SLOT_BITS)-1:0] freed,
    output wire [100*(1<<SLOT_BITS)-1:0] about, // a slot's: {word 254, trigger, dropped, last, plain, first}
    output wire [1:0]  code         // the blocks' width code
);

    localparam SLOTS = 1 << SLOT_BITS;
    localparam [1:0] W8 = 2'd0, W16 = 2'd1, W32 = 2'd2, W4 = 2'd3;
    integer i0, i1, i2, i3, i4, i5, i6, i7;     // a loop variable for each block that has loops

    // ---- the capture: its width, and when it begins and ends ----
    reg        active_was = 1'b0;
    reg [1:0]  wd = W8;
    reg [2:0]  apart = 3'd3;            // the bits between two samples compared are 2^apart
    reg [3:0]  k_now = 4'd4;            // samples in a word
    reg [4:0]  quiet = 5'd0;            // clocks `active` has been low, to 16
    reg        finish_owed = 1'b0;
    reg        finished = 1'b1;
    assign     begin_capture = active && !active_was;
    assign     code = wd;
    always @(posedge clk) begin
        active_was <= active;
        if (begin_capture) begin
            wd <= width;
            apart <= width == W4 ? 3'd2 - {1'b0, fold} : {1'b0, width} + 3'd3;
        end
        k_now <= wd == W4 ? 4'd8 : wd == W8 ? 4'd4 : wd == W16 ? 4'd2 : 4'd1;
        if (active) quiet <= 5'd0;
        else if (quiet != 5'd16) quiet <= quiet + 5'd1;
    end

    // =====================================================================================
    // Stage 1: the word's change
    // =====================================================================================
    reg        s1_valid = 1'b0, s1_cut = 1'b0, s1_easy = 1'b0;
    reg [31:0] s1_word = 32'd0;         // also the word before the one that comes
    reg [31:0] s1_change = 32'd0;
    reg [31:0] earlier;
    always @*
        case (apart)
            3'd0: earlier = {in_word[30:0], s1_word[31]};
            3'd1: earlier = {in_word[29:0], s1_word[31:30]};
            3'd2: earlier = {in_word[27:0], s1_word[31:28]};
            3'd3: earlier = {in_word[23:0], s1_word[31:24]};
            3'd4: earlier = {in_word[15:0], s1_word[31:16]};
            default: earlier = s1_word;
        endcase
    always @(posedge clk) begin
        s1_valid <= in_valid && active;
        if (in_valid) begin
            s1_cut <= in_cut;
            s1_easy <= in_easy;
            s1_word <= in_word;
            s1_change <= in_word ^ earlier;
        end
    end

    // =====================================================================================
    // Stage 2: which groups changed; the last two changes, whichever block they were in
    // =====================================================================================
    reg        s2_valid = 1'b0, s2_cut = 1'b0, s2_easy = 1'b0;
    reg [31:0] s2_word = 32'd0, s2_change = 32'd0;
    reg [7:0]  s2_mask = 8'd0;
    reg        s2_as_last = 1'b0, s2_as_before = 1'b0;
    reg [31:0] last = 32'd0, before = 32'd0;
    reg [7:0]  mask;
    always @* for (i2 = 0; i2 < 8; i2 = i2 + 1) mask[i2] = s1_change[4*i2 +: 4] != 4'd0;
    always @(posedge clk) begin
        s2_valid <= s1_valid;
        s2_cut <= s1_cut;
        s2_easy <= s1_easy;
        s2_word <= s1_word;
        s2_change <= s1_change;
        s2_mask <= mask;
        s2_as_last <= s1_change == last;
        s2_as_before <= s1_change == before;
        if (s1_valid && mask != 8'd0) begin
            last <= s1_change;
            before <= last;
        end
    end

    // =====================================================================================
    // Stage 3: what is written of it, the gap apart, and how many groups that is
    // =====================================================================================
    reg        s3_valid = 1'b0, s3_cut = 1'b0, s3_easy = 1'b0;
    reg [31:0] s3_word = 32'd0, s3_change = 32'd0;
    reg [7:0]  s3_mask = 8'd0;
    reg        s3_any = 1'b0;           // the word has a change
    reg        s3_many = 1'b0;          // in two groups or more
    reg        s3_as_last = 1'b0, s3_as_before = 1'b0;
    reg [2:0]  s3_only = 3'd0;          // with one group: which
    reg [3:0]  s3_takes = 4'd0;         // written in full: 2, or 3 and the changed groups
    reg [3:0]  n;
    reg [2:0]  only;
    always @* begin
        n = 4'd0;
        only = 3'd0;
        for (i3 = 0; i3 < 8; i3 = i3 + 1) begin
            n = n + {3'd0, s2_mask[i3]};
            if (s2_mask[i3]) only = only | i3[2:0];
        end
    end
    wire       many = (s2_mask & (s2_mask - 8'd1)) != 8'd0;
    always @(posedge clk) begin
        s3_valid <= s2_valid;
        s3_cut <= s2_cut;
        s3_easy <= s2_easy;
        s3_word <= s2_word;
        s3_change <= s2_change;
        s3_mask <= s2_mask;
        s3_any <= s2_mask != 8'd0;
        s3_many <= many;
        s3_as_last <= s2_as_last;
        s3_as_before <= s2_as_before;
        s3_only <= only;
        s3_takes <= many ? n + 4'd3 : 4'd2;
    end

    // =====================================================================================
    // The decision: the block in work
    // =====================================================================================
    reg        in_block = 1'b0;         // a block holds a word
    reg        plain_live = 1'b1;       // it holds fewer than 250
    reg        at_250 = 1'b0;           // it holds 250
    reg [17:0] words = 18'd0;           // how many it holds
    reg [10:0] used = 11'd8;            // groups of 4 bits used, the first word's 8 among them
    reg [1:0]  gap_kind = 2'd0;         // the gap so far: 0 to 11, to 27, to 283, more
    reg [16:0] gap = 17'd0;             // beyond the kinds before
    reg        have_last = 1'b0, have_before = 1'b0;    // `last` and `before` are of this block
    reg [FLUSH_BITS:0] age = {(FLUSH_BITS+1){1'b0}};
    reg [63:0] next_index = 64'd0;      // the index of the next word's first sample
    reg [63:0] block_first = 64'd0;
    reg        block_dropped = 1'b0;
    reg        block_trigger = 1'b0;
    reg        block_easy = 1'b0;       // it began while the link kept up
    reg        drop_owed = 1'b0;        // words were dropped since the last block began
    reg [SLOT_BITS-1:0] fill = {SLOT_BITS{1'b0}};   // the slot the block in work fills
    reg [SLOTS-1:0] slot_full = {SLOTS{1'b0}};      // a block's, until it is sent
    assign     empty = finished && slot_full == {SLOTS{1'b0}};

    // per slot, what the sender needs that is not in the RAM
    reg        m_plain [0:SLOTS-1];
    reg        m_last [0:SLOTS-1];
    reg        m_dropped [0:SLOTS-1];
    reg        m_trigger [0:SLOTS-1];
    reg [7:0]  m_used [0:SLOTS-1];      // the words of the payload
    reg [23:0] m_count [0:SLOTS-1];     // word 254, bits 31:8
    reg [63:0] m_first [0:SLOTS-1];
    initial for (i0 = 0; i0 < SLOTS; i0 = i0 + 1) begin
        m_plain[i0] = 1'b0; m_last[i0] = 1'b0; m_dropped[i0] = 1'b0; m_trigger[i0] = 1'b0;
        m_used[i0] = 8'd0; m_count[i0] = 24'd0; m_first[i0] = 64'd0;
    end
    genvar s;
    generate for (s = 0; s < SLOTS; s = s + 1) begin : slots
        assign about[100*s +: 100] = {m_count[s], m_used[s], m_trigger[s], m_dropped[s], m_last[s],
                                      m_plain[s], m_first[s]};
    end endgenerate

    wire        saves_little = &used[10:7];             // 1,920 or more
    wire        plain_due = saves_little || block_easy && used[10:7] >= easy_from;
    wire        full = &used[10:6];                     // 1,984 or more
    wire        flush_due = age[FLUSH_BITS];
    wire        cont = in_block && !flush_due && !s3_cut;
    wire        goes_plain = (plain_live || at_250) && plain_due;
    wire        takes = s3_valid && cont && (plain_live || !(at_250 && plain_due) && !(s3_any && full));
    wire        needs_block = s3_valid && !takes;
    wire        finish_now = finish_owed && !s3_valid && (in_block || !slot_full[fill]);
    wire        send = needs_block && in_block || finish_now;
    wire [SLOT_BITS-1:0] target = in_block ? fill + 1'b1 : fill;
    wire        new_block = needs_block && !slot_full[target];
    wire        drop_word = needs_block && slot_full[target];

    // what the word writes (nothing more once the block will go plain)
    wire        writes = takes && s3_any && !(plain_live && saves_little);
    wire        as_last = s3_as_last && have_last;
    wire        as_before = s3_as_before && have_before;
    wire        again = as_last || as_before;
    wire [2:0]  gap_takes = gap_kind == 2'd3 ? 3'd5 : {1'b0, gap_kind} + 3'd1;
    wire [4:0]  word_takes = {1'b0, again ? 4'd1 : s3_takes} + {2'd0, gap_takes};
    wire        gap_ends = gap_kind == 2'd0 && gap[3:0] == 4'd11 || gap_kind == 2'd1 && &gap[3:0]
                           || gap_kind == 2'd2 && &gap[7:0];

    // the payload's words of a block of changes, the last maybe not full
    wire [7:0]  used_words = used[10:3] + {7'd0, used[2:0] != 3'd0};

    // to the writer of changes: a long gap first (`g`), then the rest (`h`), a clock behind it; or
    // that the block ends
    reg        h_valid = 1'b0, h_end = 1'b0;
    reg        h_gap = 1'b0;            // with the gap, which is short
    reg        h_many = 1'b0;
    reg [3:0]  h_code = 4'd0, h_what = 4'd0;
    reg [7:0]  h_mask = 8'd0;
    reg [31:0] h_change = 32'd0;
    reg [3:0]  h_at = 4'd0;             // the place of its first group in 16
    reg [3:0]  h_takes = 4'd0;
    wire       g_valid = writes && gap_kind != 2'd0;

    always @(posedge clk) begin
        // to the plain buffer, a clock later
        plain_put <= takes && plain_live || new_block;
        plain_at <= needs_block ? {target, 8'd0} : {fill, words[7:0]};
        plain_word <= s3_word;
        h_valid <= writes;
        h_end <= send;
        h_gap <= gap_kind == 2'd0;
        h_many <= s3_many && !again;
        h_code <= gap[3:0];
        h_what <= as_last ? 4'd1 : as_before ? 4'd2 : s3_many ? 4'd3 : {1'b1, s3_only};
        h_mask <= s3_mask;
        h_change <= s3_change;
        if (again || !writes) begin
            h_mask <= 8'd0;
            h_change <= 32'd0;
        end
        h_at <= used[3:0] + (gap_kind == 2'd0 ? 4'd0 : {1'b0, gap_takes});
        h_takes <= (again ? 4'd1 : s3_takes) + {3'd0, gap_kind == 2'd0};

        if (begin_capture) begin
            fill <= {SLOT_BITS{1'b0}};
            in_block <= 1'b0;
            next_index <= 64'd0;
            drop_owed <= 1'b0;
            finish_owed <= 1'b0;
            finished <= 1'b0;
            age <= {(FLUSH_BITS+1){1'b0}};
        end else begin
            if (!active && quiet == 5'd15 && !finished) finish_owed <= 1'b1;
            if (in_block && !flush_due) age <= age + 1'b1;
            if (s3_valid) next_index <= next_index + {60'd0, k_now};

            // the block that goes, to the sender
            if (send) begin
                slot_full[fill] <= 1'b1;
                m_plain[fill] <= in_block && goes_plain;
                m_last[fill] <= finish_now;
                m_dropped[fill] <= in_block ? block_dropped : drop_owed;
                m_trigger[fill] <= in_block && block_trigger;
                m_first[fill] <= in_block ? block_first : next_index;
                m_used[fill] <= !in_block ? 8'd0 : goes_plain ? words[7:0] : used_words;
                m_count[fill] <= in_block && goes_plain
                    ? {{8'd0, words[7:0]} << (wd == W4 ? 3 : wd == W8 ? 2 : wd == W16 ? 1 : 0), 8'd0}
                    : {1'b0, apart, 2'b00, in_block ? words : 18'd0};
                fill <= fill + 1'b1;
                in_block <= 1'b0;
                if (finish_now) begin
                    finish_owed <= 1'b0;
                    finished <= 1'b1;
                    drop_owed <= 1'b0;
                end
            end

            if (takes) begin
                words <= words + 18'd1;
                at_250 <= plain_live && words[7:0] == 8'd249;
                if (words[7:0] == 8'd249) plain_live <= 1'b0;
                if (writes) used <= used + {6'd0, word_takes};
                if (s3_any) begin
                    gap <= 17'd0;
                    gap_kind <= 2'd0;
                    have_last <= 1'b1;
                    have_before <= have_last;
                end else begin
                    gap <= gap_ends ? 17'd0 : gap + 17'd1;
                    if (gap_ends) gap_kind <= gap_kind + 2'd1;
                end
            end
            if (new_block) begin
                in_block <= 1'b1;
                plain_live <= 1'b1;
                at_250 <= 1'b0;
                words <= 18'd1;
                used <= 11'd8;
                gap <= 17'd0;
                gap_kind <= 2'd0;
                have_last <= 1'b0;
                have_before <= 1'b0;
                age <= {(FLUSH_BITS+1){1'b0}} + 1'b1;
                block_first <= next_index;
                block_dropped <= drop_owed;
                block_trigger <= s3_cut;
                block_easy <= s3_easy;
                drop_owed <= 1'b0;
            end
            if (drop_word) begin
                drop_owed <= 1'b1;
                lost <= lost + 32'd1;
            end
        end
        // the sender's: a slot written out is free again
        for (i1 = 0; i1 < SLOTS; i1 = i1 + 1) if (freed[i1]) slot_full[i1] <= 1'b0;
    end

    // =====================================================================================
    // The writer of changes. Up to 12 groups a clock, in the order of 12 lanes: the gap's code,
    // what changed, the mask's two, the changed groups; or a long gap's code and its groups
    // =====================================================================================
    // a: the lanes, and the places in 16 of the first three; the changed groups begin at a_from
    reg [15:0] a_front = 16'd0;         // lanes 0 to 3
    reg [3:0]  a_there = 4'd0;
    reg [31:0] a_groups = 32'd0;        // lanes 4 to 11
    reg [7:0]  a_mask = 8'd0;
    reg [3:0]  a_at = 4'd0, a_what_at = 4'd0;
    reg [3:0]  a_takes = 4'd0;
    reg        a_end = 1'b0;
    always @(posedge clk) begin
        a_end <= h_end;
        // (the two never come in one clock: the word before one with a gap wrote nothing)
        a_front <= 16'd0;
        a_there <= 4'd0;
        if (h_valid) begin
            a_front <= {h_many ? h_mask : 8'd0, h_what, h_gap ? h_code : 4'd0};
            a_there <= {{2{h_many}}, 1'b1, h_gap};
        end else if (g_valid) begin
            a_front <= {12'd0, gap_kind == 2'd3 ? {3'b111, gap[16]} : {3'b110, gap_kind[1]}};
            a_there <= 4'b0001;
        end
        a_groups <= h_change;
        a_mask <= h_mask;
        if (g_valid) begin
            a_groups[15:0] <= gap[15:0];
            a_mask[3:0] <= gap_kind == 2'd3 ? 4'b1111 : {2'b00, gap_kind[1], 1'b1};
        end
        a_at <= h_valid ? h_at : used[3:0];
        a_takes <= h_valid ? h_takes : g_valid ? {1'b0, gap_takes} : 4'd0;
        a_what_at <= h_at + {3'd0, h_gap};
        if (!h_valid) a_what_at <= used[3:0];
    end

    // b: the changed groups' order among themselves
    reg [15:0] b_front = 16'd0;
    reg [3:0]  b_there = 4'd0;
    reg [31:0] b_groups = 32'd0;
    reg [7:0]  b_mask = 8'd0;
    reg [2:0]  b_order [0:7];
    reg [3:0]  b_at = 4'd0, b_what_at = 4'd0, b_from = 4'd0;
    reg [4:0]  b_to = 5'd0;             // the place after the last group, from the first's 16
    reg        b_end = 1'b0;
    reg [2:0]  below;
    always @(posedge clk) begin
        b_end <= a_end;
        b_front <= a_front;
        b_there <= a_there;
        b_groups <= a_groups;
        b_mask <= a_mask;
        b_at <= a_at;
        b_what_at <= a_what_at;
        b_from <= a_what_at + (a_there[2] ? 4'd3 : 4'd1);
        b_to <= {1'b0, a_at} + {1'b0, a_takes};
        below = 3'd0;
        for (i4 = 0; i4 < 8; i4 = i4 + 1) begin
            b_order[i4] <= below;
            below = below + {2'd0, a_mask[i4]};
        end
    end

    // c: each lane's place; 0 for a lane with nothing, whose bits are 0 too
    reg [3:0]  c_group [0:11];
    reg [3:0]  c_place [0:11];
    reg [1:0]  c_full = 2'b00;          // the lower, the upper 8 places are full after these
    reg [1:0]  c_round = 2'b00;         // places before c_low in this half are of its next word
    reg [2:0]  c_past = 3'd0;           // for places 0 to 2 of a half: the first group's is higher
    reg        c_end = 1'b0;
    always @(posedge clk) begin
        for (i5 = 0; i5 < 4; i5 = i5 + 1) c_group[i5] <= b_front[4*i5 +: 4];
        for (i5 = 0; i5 < 8; i5 = i5 + 1) c_group[4 + i5] <= b_groups[4*i5 +: 4];
        c_place[0] <= b_there[0] ? b_at : 4'd0;
        c_place[1] <= b_there[1] ? b_what_at : 4'd0;
        c_place[2] <= b_there[2] ? b_what_at + 4'd1 : 4'd0;
        c_place[3] <= b_there[3] ? b_what_at + 4'd2 : 4'd0;
        for (i5 = 0; i5 < 8; i5 = i5 + 1) c_place[4 + i5] <= b_mask[i5] ? b_from + {1'b0, b_order[i5]} : 4'd0;
        c_full[0] <= b_end || (b_at[3] ? &b_to[4:3] : |b_to[4:3]);
        c_full[1] <= b_end || b_to[4];
        c_round <= {b_at[3], !b_at[3]};
        c_past <= {b_at[2:0] > 3'd2, b_at[2:0] > 3'd1, b_at[2:0] != 3'd0};
        c_end <= b_end;
    end

    // d, e: the switches. At level l the lanes that differ in bit l alone swap or not, so that each
    // group gets to a lane with its place's bit l. No two groups ever want one lane: their places
    // follow each other in the lanes' order (checked for every mask and place).
    reg [6:0]  l0 [0:15];               // {place's bits 3:1, group}
    reg [5:0]  l1 [0:15];
    reg [5:0]  d_lane [0:15];
    reg [4:0]  l2 [0:15];
    reg [63:0] e_groups = 64'd0;
    reg [1:0]  d_full = 2'b00, d_round = 2'b00, e_full = 2'b00;
    reg [2:0]  d_past = 3'd0;
    reg        d_end = 1'b0, e_end = 1'b0;
    reg [2:0]  e_next [0:1];            // places 0 to 2 of each half are of its next word
    reg [7:0]  in0 [0:15];
    always @* begin
        for (i6 = 0; i6 < 16; i6 = i6 + 1) in0[i6] = i6 < 12 ? {c_place[i6 % 12], c_group[i6 % 12]} : 8'd0;
        for (i6 = 0; i6 < 16; i6 = i6 + 1)
            l0[i6] = {in0[i6][7:5], in0[i6][3:0]} & {7{in0[i6][4] == i6[0]}}
                  | {in0[i6 ^ 1][7:5], in0[i6 ^ 1][3:0]} & {7{in0[i6 ^ 1][4] == i6[0]}};
        for (i6 = 0; i6 < 16; i6 = i6 + 1)
            l1[i6] = {l0[i6][6:5], l0[i6][3:0]} & {6{l0[i6][4] == i6[1]}}
                  | {l0[i6 ^ 2][6:5], l0[i6 ^ 2][3:0]} & {6{l0[i6 ^ 2][4] == i6[1]}};
        for (i6 = 0; i6 < 16; i6 = i6 + 1)
            l2[i6] = {d_lane[i6][5], d_lane[i6][3:0]} & {5{d_lane[i6][4] == i6[2]}}
                  | {d_lane[i6 ^ 4][5], d_lane[i6 ^ 4][3:0]} & {5{d_lane[i6 ^ 4][4] == i6[2]}};
    end
    always @(posedge clk) begin
        for (i7 = 0; i7 < 16; i7 = i7 + 1) begin
            d_lane[i7] <= l1[i7];
            e_groups[4*i7 +: 4] <= l2[i7][3:0] & {4{l2[i7][4] == i7[3]}} | l2[i7 ^ 8][3:0] & {4{l2[i7 ^ 8][4] == i7[3]}};
        end
        d_full <= c_full;
        d_round <= c_round;
        d_past <= c_past;
        d_end <= c_end;
        e_full <= d_full;
        e_next[0] <= {3{d_round[0]}} & d_past;
        e_next[1] <= {3{d_round[1]}} & d_past;
        e_end <= d_end;
    end

    // Known from the first clock on, as on the chip, where a register starts at 0: what is unknown here
    // when the clock starts would stay in the words that are filling until the first block ends.
    integer i8;
    initial begin
        for (i8 = 0; i8 < 12; i8 = i8 + 1) begin c_group[i8] = 4'd0; c_place[i8] = 4'd0; end
        for (i8 = 0; i8 < 16; i8 = i8 + 1) d_lane[i8] = 6'd0;
        for (i8 = 0; i8 < 8; i8 = i8 + 1) b_order[i8] = 3'd0;
        e_next[0] = 3'd0; e_next[1] = 3'd0;
    end

    // f: the two words that are filling. One that is full is written the clock after, and what came
    // with its last groups for the word after it in the same places (3 at most) follows from f_over
    reg [31:0] f_word [0:1];
    reg [11:0] f_over [0:1];
    reg [1:0]  f_full = 2'b00;
    reg        f_end = 1'b0;
    reg [SLOT_BITS-1:0] f_slot = {SLOT_BITS{1'b0}};
    reg [6:0]  f_at [0:1];              // where in its bank of the RAM; the payload's word / 2
    integer h;
    initial begin
        f_word[0] = 32'd0; f_word[1] = 32'd0; f_over[0] = 12'd0; f_over[1] = 12'd0;
        f_at[0] = 7'd1; f_at[1] = 7'd0;
    end
    always @(posedge clk) begin
        f_full <= e_full;
        f_end <= e_end;
        for (h = 0; h < 2; h = h + 1) begin
            f_word[h] <= (f_full[h] ? {20'd0, f_over[h]} : f_word[h])
                       | e_groups[32*h +: 32] & ~{20'd0, {4{e_next[h][2]}}, {4{e_next[h][1]}}, {4{e_next[h][0]}}};
            f_over[h] <= e_groups[32*h +: 12] & {{4{e_next[h][2]}}, {4{e_next[h][1]}}, {4{e_next[h][0]}}};
            if (f_full[h]) f_at[h] <= f_at[h] + 7'd1;
        end
        if (f_end) begin
            f_slot <= f_slot + 1'b1;
            f_at[0] <= 7'd1;
            f_at[1] <= 7'd0;
        end
        if (begin_capture) f_slot <= {SLOT_BITS{1'b0}};
    end
    always @* begin
        whole = {SLOTS{1'b0}};
        whole[f_slot] = f_end;
    end
    assign changes_put = f_full;
    assign even_at = {f_slot, f_at[0]};
    assign odd_at = {f_slot, f_at[1]};
    assign even_word = f_word[0];
    assign odd_word = f_word[1];

endmodule

`default_nettype wire
