// SPDX-License-Identifier: Apache-2.0
//
// The gate between the fast design's words and its packer (issue #241; README.md, "The trigger in
// the design"), on the word clock (125 MHz). In a capture without a trigger (`gated` low) every
// word goes through, three clocks later, and so does `active`: the packer sees what it would see
// without the gate, and makes the same blocks.
//
// In a capture that waits for the trigger nothing goes to the packer. The words run through a ring
// of 1,024 in block RAM, the oldest written over. When the trigger has fired (rtl/fast_trigger.v),
// the ring hands on from BEFORE words before the trigger's sample, and goes on for the rest of the
// capture. A funnel moves the samples, by the same number of bits from then on, so that the
// trigger's sample is the first of a word. That word, the one after the BEFORE, goes with
// `out_cut`, so that the packer begins a block with it. The capture that the packer sees therefore
// begins exactly BEFORE words before the trigger.
//
// How fast it hands on. The ring has some 400 words to catch up on. In 16 clocks it gives 15 words
// at most, because the packer writes 256 words for the 250 of a block that does not pack: at a word
// in every clock it would drop some (gateware/packer/README.md), and the block before the
// trigger's would not be out when that one needs its place. Words that come in at more than that
// (the rates above the plain tops) fill the ring slowly; from CROWDED words on it gives one in every
// clock, as many as can come, so it never overflows, and what is too much is dropped by the packer,
// which says so.
//
// A trigger that fires before BEFORE words have come has fewer before it: the capture then begins
// with its first word.
//
// A word goes out when the one after it has come, since it may hold bits of both. When `active`
// falls, what the ring still holds is dropped: samples from after the last one handed on, never one
// from the middle. If the trigger has not fired the packer has had no word, and the capture is its
// empty last block.

`default_nettype none

module trigger_gate #(
    parameter [10:0] BEFORE = 11'd250,  // the words before the trigger's: a plain block's
    // the samples the driver keeps before the trigger's (its KEPT_BEFORE_TRIGGER)
    parameter [12:0] KEPT = 13'd32
) (
    input  wire        clk,
    input  wire        active,          // the capture runs
    input  wire        gated,           // it waits for the trigger; holds while `active` is high
    input  wire [2:0]  sample_bits,     // log2 of the bits a kept sample has in a word: 0 to 5
    input  wire        word_valid,
    input  wire [31:0] word,
    input  wire        fired,           // the trigger's: high until `active` falls
    input  wire [15:0] fired_at,        // the sample's number, its low 16 bits
    // the trigger's: the first sample it looks at, set while `active` is low (below)
    output reg  [12:0] look_from = 13'd0,
    // the packer's
    output reg         out_active = 1'b0,
    output reg         out_valid = 1'b0,
    output reg  [31:0] out_word = 32'd0,
    output reg         out_cut = 1'b0
);

    // ---- where the trigger begins to look ----
    // The driver keeps KEPT samples before the trigger's: from BEFORE words into the capture on,
    // those are the KEPT before that place. Looking from the first of them, no match is shown
    // before the one it fired on. A trigger before BEFORE words has fewer words before it (below)
    // and the driver shows from the same sample on (issue #491).
    always @(posedge clk)
        if (!active) look_from <= ({2'd0, BEFORE} << (3'd5 - sample_bits)) - KEPT;

    // ---- the ring ----
    reg  [31:0] ring [0:1023];
    reg  [10:0] write_at = 11'd0;       // the number of the next word, modulo 2,048
    reg  [10:0] read_at = 11'd0;
    wire        taken = word_valid && active;
    reg         lapped = 1'b0;          // the words' numbers have come round, past 2,047
    always @(posedge clk) begin
        if (!active) lapped <= 1'b0;
        else if (word_valid && write_at == 11'h7ff) lapped <= 1'b1;
    end
    always @(posedge clk) begin
        if (taken) ring[write_at[9:0]] <= word;
        if (!active) write_at <= 11'd0;
        else if (word_valid) write_at <= write_at + 11'd1;
    end

    // ---- where the trigger's sample is: the word's number, and the bits before it in the word ----
    reg  [15:0] bit_at = 16'd0;
    reg  [4:0]  shift = 5'd0;           // 0 without a trigger
    reg         found = 1'b0;           // `bit_at` is the trigger's
    reg         open = 1'b0;
    always @(posedge clk) begin
        bit_at <= fired_at << sample_bits;
        found <= active && gated && fired;
        open <= active && found;
        if (!active) shift <= 5'd0;
        else if (found && !open) shift <= bit_at[4:0];
    end

    // ---- reading ----
    // from BEFORE words before the trigger's, or from the capture's first word when it has fewer
    wire [11:0] back = {1'b0, bit_at[15:5]} - {1'b0, BEFORE};
    wire        early = !lapped && back[11];
    reg  [7:0]  ahead = BEFORE[7:0];    // the words handed on before the trigger's
    wire [10:0] waiting = write_at - read_at;
    reg         crowded = 1'b0;         // CROWDED: 768 words or more
    reg  [3:0]  beat = 4'd0;
    wire        read = open && write_at != read_at && (beat != 4'd15 || crowded);
    reg  [31:0] entry = 32'd0;
    reg         entry_here = 1'b0;
    always @(posedge clk) begin
        crowded <= open && waiting >= 11'd768;
        beat <= beat + 4'd1;
        entry <= ring[read_at[9:0]];
        entry_here <= active && read;
        if (!open) ahead <= early ? bit_at[12:5] : BEFORE[7:0];
        if (!open) read_at <= early ? 11'd0 : back[10:0];
        else if (read) read_at <= read_at + 11'd1;
    end

    // ---- the funnel: a word of the ring and the one after it, `shift` bits on ----
    reg  [31:0] low = 32'd0;            // the word before `entry`; without a trigger the word itself
    reg         low_here = 1'b0;        // without a trigger: there is one
    reg         primed = 1'b0;          // with a trigger: `low` is the ring's
    reg  [38:0] part = 39'd0;
    reg         part_here = 1'b0;
    wire [63:0] both = {entry, low};
    wire [32:0] nearly = part[shift[2:1]*2 +: 33];
    reg  [7:0]  given = 8'd0;           // words handed on, to the trigger's
    reg         past = 1'b0;            // and that one too
    reg  [1:0]  active_on = 2'b00;
    always @(posedge clk) begin
        low_here <= taken && !gated;
        if (!gated) low <= word;
        else if (entry_here) low <= entry;
        primed <= active && (primed || entry_here);

        part <= both[{shift[4:3], 3'd0} +: 39];
        part_here <= gated ? active && entry_here && primed : low_here;

        out_word <= shift[0] ? nearly[32:1] : nearly[31:0];
        out_valid <= part_here && (active || !gated);
        out_cut <= active && gated && part_here && given == ahead && !past;
        if (!active) begin
            given <= 8'd0;
            past <= 1'b0;
        end else if (gated && part_here && !past) begin
            given <= given + 8'd1;
            past <= given == ahead;
        end
        {out_active, active_on} <= {active_on, active};
    end

endmodule

`default_nettype wire
