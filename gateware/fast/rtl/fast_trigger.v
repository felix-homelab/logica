// SPDX-License-Identifier: Apache-2.0
//
// The trigger of the fast design (issue #241; README.md, "The trigger"): up to 16 levels that
// complete in order, each with a condition on every one of the 32 inputs and a count, exact to the
// sample at every divide, on the word clock (125 MHz). The rule is devices/fnirsi-dla/docs/
// packed-stream.md, "The trigger"; its reference is `trigger::Trigger` in the protocol crate. The
// samples are the divider's (rtl/fast_divide.v), up to 8 a clock, of all 32 inputs, so whether an
// input is captured makes no difference, and neither does the capture's width or fold.
//
// Only one level is compared at a time. The samples go into a buffer in block RAM, an entry for
// each clock that brings any, and the compare reads them from there. When a level completes, what
// is behind it in the pipeline was compared with the wrong level: it comes to nothing, the next
// level's conditions are loaded, and the reading goes back to the entry in which the level
// completed, to look from the sample after. So no sample is missed, however close two levels are.
//
//   clock  0  `hit`: a level completes in the entry at `sum_at`
//          1-4  its successor's conditions are asked for, a word of the table a clock
//          5  its count is asked for; the entry at `sum_at` is read again
//          6  the entry is there (`entry`), and so are the conditions
//          7  `parts`: the conditions of each slot, AND-ed in groups
//          8  `match`: the slots that match
//          9  `sum`: how many counted up to each slot; `hit` again
//
// That is 9 clocks a level, and they are the only ones the reading ever falls behind: at most
// 15 times in a capture, so the buffer never holds more than 150 entries of its 512, by
// construction, and needs no way to say that it is full. sim/trigger_tb.v asserts it. A longer
// pipeline costs 15 entries for each clock, never a sample.
//
// Everything holds its place while `active` is high; one clock of low starts it again. The table
// must not change while it is high: its words are read as the levels come up.

`default_nettype none

module fast_trigger (
    input  wire         clk,
    input  wire         active,     // the capture runs and waits for the trigger; low: start again
    input  wire [12:0]  from,       // the first sample to look at: 250 times the samples in a word
    input  wire [3:0]   count,      // the samples of this clock, 0 to 4 or 8, the first in slot 0
    input  wire [255:0] samples,    // slot s, input i: samples[32*s + i]
    // the table in force, the words of its frame (rtl/fast_settings.v): a clock after `table_at`
    output reg  [6:0]   table_at,
    input  wire [31:0]  table_word,
    output reg          fired = 1'b0,       // holds until `active` falls
    output reg  [15:0]  fired_at = 16'd0,   // the sample it fired on, its number's low 16 bits
    output reg  [4:0]   level = 5'd0        // the levels completed
);
    integer s, g;

    // ---- 1. the buffer: the samples, how many, the number of the first, the slots to look at ----
    // 283 bits of the 288 that eight block RAMs are wide
    reg  [282:0] buffer [0:511];
    reg  [8:0]   write_at = 9'd0;
    reg  [15:0]  number = 16'd0;
    reg  [12:0]  to_go = 13'd0;         // samples still to come before the first to look at
    wire [13:0]  to_go_next = {1'b0, to_go} - {10'd0, count};
    reg  [7:0]   look;
    always @* begin
        for (s = 0; s < 8; s = s + 1)
            look[s] = s < count && to_go[12:3] == 10'd0 && to_go[2:0] <= s;
    end
    always @(posedge clk) begin
        if (!active) begin
            write_at <= 9'd0;
            number <= 16'd0;
            to_go <= from;
        end else if (count != 4'd0) begin
            write_at <= write_at + 9'd1;
            number <= number + {12'd0, count};
            to_go <= to_go_next[13] ? 13'd0 : to_go_next[12:0];
        end
        if (count != 4'd0) buffer[write_at] <= {look, number, count[2:0], samples};
    end

    // ---- 2. the level's conditions and count from the table ----
    localparam [2:0] LEVELS = 3'd0, CONDITIONS = 3'd1, COUNT = 3'd5, NOTHING = 3'd6;
    wire         hit;                   // a level completes, see 5.
    reg          last = 1'b0;           // the level in work is the table's last
    reg  [2:0]   ask = LEVELS;          // what is asked for: 1 to 4 the conditions of 8 inputs each
    reg  [2:0]   come = NOTHING;        // what `table_word` is
    reg  [3:0]   last_level = 4'd0;
    reg  [95:0]  codes = 96'd0;         // three planes of 32 bits: bit b of input i's code at 32*b + i
    reg          edges = 1'b0;          // one of the conditions is an edge
    reg  [7:0]   left = 8'd0;           // how often the level still has to count
    reg  [23:0]  fresh;                 // the word's codes, as planes
    reg          fresh_edges;
    integer      i, b;
    always @* begin
        case (ask)
            LEVELS: table_at = 7'd0;
            COUNT: table_at = {5'd0, level[3:2]} + 7'd1;
            default: table_at = {1'b0, level[3:0], ask[1:0] - 2'd1} + 7'd5;
        endcase
        fresh_edges = 1'b0;
        for (i = 0; i < 8; i = i + 1) begin
            for (b = 0; b < 3; b = b + 1) fresh[8*b + i] = table_word[4*i + b];
            fresh_edges = fresh_edges || table_word[4*i + 2] || table_word[4*i +: 2] == 2'b11;
        end
    end
    always @(posedge clk) begin
        if (!active) begin
            ask <= LEVELS;
            come <= NOTHING;
        end else begin
            if (hit) ask <= last ? NOTHING : CONDITIONS;
            else if (ask != NOTHING) ask <= ask + 3'd1;
            come <= ask;
        end
        if (come == LEVELS) last_level <= table_word[11:8] - 4'd1;
        if (come >= CONDITIONS && come < COUNT) begin
            for (b = 0; b < 3; b = b + 1)
                codes[32*b +: 32] <= {fresh[8*b +: 8], codes[32*b + 8 +: 24]};
            edges <= fresh_edges || come != CONDITIONS && edges;
        end
        last <= level[3:0] == last_level;
    end

    // ---- 3. reading, from the start or from the entry where a level completed ----
    reg  [8:0]   read_at = 9'd0;
    wire         read = (ask == COUNT || ask == NOTHING) && level <= {1'b0, last_level}
                        && read_at != write_at;
    reg          entry_here = 1'b0;
    reg  [8:0]   entry_at = 9'd0;
    reg  [282:0] entry = 283'd0;
    wire [31:0]  entry_sample [0:7];
    wire [2:0]   entry_count = entry[258:256];      // 0 for 8
    wire [15:0]  entry_number = entry[274:259];
    wire [7:0]   entry_look = entry[282:275];
    genvar       n;
    generate
        for (n = 0; n < 8; n = n + 1) begin : slot
            assign entry_sample[n] = entry[32*n +: 32];
        end
    endgenerate
    reg  [8:0]   sum_at = 9'd0;
    reg  [7:0]   hits;                  // the slot in which the level completes, see 5.
    reg          went_back = 1'b0;      // `hit` a clock ago, and in which slot
    reg  [7:0]   hits_before = 8'd0;
    reg  [7:0]   after = 8'hff;         // the slots of the next entry the level may look at
    reg  [31:0]  before = 32'd0;        // the last sample of the entry before
    reg          begun = 1'b0;          // there was one
    always @(posedge clk) begin
        entry <= buffer[read_at];
        entry_at <= read_at;
        entry_here <= active && read && !hit;
        if (!active) read_at <= 9'd0;
        else if (hit) read_at <= sum_at;
        else if (read) read_at <= read_at + 9'd1;

        went_back <= hit;
        hits_before <= hits;
        if (!active || entry_here) after <= 8'hff;
        else if (went_back) begin
            for (s = 0; s < 8; s = s + 1) after[s] <= (hits_before & ((8'd1 << s) - 8'd1)) != 8'd0;
        end
        if (entry_here) begin
            case (entry_count)
                3'd1: before <= entry_sample[0];
                3'd2: before <= entry_sample[1];
                3'd3: before <= entry_sample[2];
                3'd4: before <= entry_sample[3];
                default: before <= entry_sample[7];
            endcase
        end
        begun <= active && (begun || entry_here);
    end

    // ---- 4. the compare: 8 samples with one level ----
    // an input's condition is a function of its code, the sample and the one before: 5 bits
    function [31:0] holds(input [95:0] code, input [31:0] now, input [31:0] was);
        holds = ~code[95:64] & ~code[63:32] & (now ~^ code[31:0])       // 0 low, 1 high
              | code[63:32] & ~code[31:0]                               // 2 off
              | code[63:32] & code[31:0] & now & ~was                   // 3 rising
              | code[95:64] & ~code[31:0] & ~now & was                  // 4 falling
              | code[95:64] & code[31:0] & (now ^ was);                 // 5 either edge
    endfunction
    reg          parts_here = 1'b0, match_here = 1'b0;
    reg  [8:0]   parts_at = 9'd0, match_at = 9'd0;
    reg  [2:0]   parts_count = 3'd0, match_count = 3'd0;
    reg  [55:0]  parts = 56'd0;         // of slot s at 7 s: inputs 0-4, 5-9 ... 30-31 with the slot's own
    reg  [7:0]   match = 8'd0;
    reg          held = 1'b0;           // the last sample of the entry before matched
    reg  [31:0]  held_now;
    always @(posedge clk) begin
        parts_here <= active && entry_here;
        parts_at <= entry_at;
        parts_count <= entry_count;
        for (s = 0; s < 8; s = s + 1) begin
            held_now = holds(codes, entry_sample[s], s == 0 ? before : entry_sample[(s + 7) % 8]);
            for (g = 0; g < 6; g = g + 1) parts[7*s + g] <= &held_now[5*g +: 5];
            // the capture's first sample has no edge
            parts[7*s + 6] <= &held_now[31:30] && entry_look[s] && after[s]
                              && (s != 0 || begun || !edges);
        end
        match_here <= active && parts_here;
        match_at <= parts_at;
        match_count <= parts_count;
        for (s = 0; s < 8; s = s + 1) match[s] <= &parts[7*s +: 7];
        if (!active) held <= 1'b0;
        else if (match_here) begin
            case (match_count)
                3'd1: held <= match[0];
                3'd2: held <= match[1];
                3'd3: held <= match[2];
                3'd4: held <= match[3];
                default: held <= match[7];
            endcase
        end
    end

    // ---- 5. the count: a level of edges counts every match, one of levels each that begins ----
    // What still comes of the pipeline after `hit` cannot complete a level: `left` is 0 then, or
    // just under it (at least -31, so its high bits are not 0), until the next level's count is
    // there. Nor does what it leaves in `held` matter: a level that goes back never looks at slot 0.
    reg          sum_here = 1'b0;
    reg  [7:0]   counts = 8'd0;
    reg  [31:0]  sum = 32'd0;           // how many count up to slot s, itself too: sum[4*s +: 4]
    reg  [7:0]   counts_now;
    reg  [3:0]   so_far;
    always @* begin
        counts_now = match & ({8{edges}} | ~{match[6:0], held});
        for (s = 0; s < 8; s = s + 1)
            hits[s] = sum_here && counts[s] && left[7:4] == 4'd0 && sum[4*s +: 4] == left[3:0];
    end
    assign hit = hits != 8'd0;
    always @(posedge clk) begin
        sum_here <= active && match_here;
        sum_at <= match_at;
        counts <= counts_now;
        so_far = 4'd0;
        for (s = 0; s < 8; s = s + 1) begin
            so_far = so_far + {3'd0, counts_now[s]};
            sum[4*s +: 4] <= so_far;
        end
        if (come == COUNT) left <= table_word[8*level[1:0] +: 8];
        else if (sum_here) left <= left - {4'd0, sum[31:28]};
        if (!active) level <= 5'd0;
        else if (hit) level <= level + 5'd1;
    end

    // ---- 6. fired: the last level's entry is read once more, for its number ----
    reg  [1:0]   ending = 2'd0;
    wire [2:0]   place = {!after[4], !after[2] && after[4] || !after[6],    // the highest slot not `after`
                          !after[1] && after[2] || !after[3] && after[4] || !after[5] && after[6] || !after[7]};
    always @(posedge clk) begin
        ending <= active ? {ending[0], hit && last} : 2'd0;
        if (ending[1]) fired_at <= entry_number + {13'd0, place};
        fired <= active && (fired || ending[1]);
    end

endmodule

`default_nettype wire
