// SPDX-License-Identifier: Apache-2.0
//
// changes_packer with four slots and a sender of 128 bits a clock on a clock of its own, the
// memory's (README.md, "128 bits a clock"; #525). The same words in on `clk`, the same blocks out on
// `clk_out`, bit for bit: changes_blocks.v makes them for both. gateware/fast has it with WIDE = 1.
//
// The slots are where the two clocks meet: the packer fills one, the sender reads another. Each slot
// has a flag in each clock, a toggle, that says it was filled (`made`) or sent (`sent`), and each side
// sees the other's through two registers, so it sees a slot whole or free later than it became so,
// never sooner. What is read of a slot besides its RAMs (`about`) stands still from one to the other.
//
// `done` and `out_idle` together say that nothing of a capture is left, as changes_packer's `done` and
// an empty FIFO behind it do; `done` is to be taken to the other clock for that. A capture begins
// (`active` rises) only once `done` is high again. `restart` drops what is left of a capture; it has to
// stay high until both say so, and `active` has to fall for the packer to end its last block.

`default_nettype none

module wide_packer #(
    parameter FLUSH_BITS = 17,      // as changes_blocks.v's
    parameter SLOT_BITS = 2         // 2^SLOT_BITS slots of a block
) (
    // the words, as changes_packer takes them
    input  wire        clk,
    input  wire        active,
    input  wire [1:0]  width,
    input  wire [1:0]  fold,
    input  wire        in_valid,
    input  wire [31:0] in_word,
    input  wire        in_cut,
    input  wire        in_easy,
    input  wire [3:0]  easy_from,
    output reg         done = 1'b1,
    output wire [31:0] lost,        // words dropped since the design was loaded
    // the blocks, 64 rows each, the first word in the low bits
    input  wire        clk_out,
    input  wire        restart,
    output wire        out_valid,
    output wire [127:0] out_data,
    input  wire        out_ready,
    output wire        out_idle
);

    localparam SLOTS = 1 << SLOT_BITS;

    wire        begin_capture, slots_empty;
    wire [SLOTS-1:0] whole;
    wire [100*SLOTS-1:0] about;
    wire [1:0]  code;
    wire        plain_put;
    wire [SLOT_BITS+7:0] plain_at;
    wire [31:0] plain_word, even_word, odd_word;
    wire [1:0]  changes_put;
    wire [SLOT_BITS+6:0] even_at, odd_at;
    reg  [SLOTS-1:0] freed = {SLOTS{1'b0}};
    changes_blocks #(.FLUSH_BITS(FLUSH_BITS), .SLOT_BITS(SLOT_BITS)) filling (
        .clk(clk), .active(active), .width(width), .fold(fold), .in_valid(in_valid), .in_word(in_word),
        .in_cut(in_cut), .in_easy(in_easy), .easy_from(easy_from), .lost(lost),
        .begin_capture(begin_capture), .empty(slots_empty), .plain_put(plain_put), .plain_at(plain_at),
        .plain_word(plain_word), .changes_put(changes_put), .even_at(even_at), .odd_at(odd_at),
        .even_word(even_word), .odd_word(odd_word), .whole(whole), .freed(freed),
        .about(about), .code(code));

    // ---- across the clocks ----
    reg  [SLOTS-1:0] made = {SLOTS{1'b0}};
    wire [SLOTS-1:0] sent;
    reg  [SLOTS-1:0] sent_met = {SLOTS{1'b0}}, sent_seen = {SLOTS{1'b0}}, sent_done = {SLOTS{1'b0}};
    always @(posedge clk) begin
        made <= made ^ whole;
        sent_met <= sent;
        sent_seen <= sent_met;
        sent_done <= sent_seen;
        freed <= sent_seen ^ sent_done;
        if (begin_capture || active) done <= 1'b0;
        else if (slots_empty) done <= 1'b1;
    end

    // ---- the slots' RAMs: a pair for each of a row's four words ----
    wire [SLOT_BITS-1:0] slot;
    wire [5:0]  row;
    wire [127:0] plain, changes;
    genvar n;
    generate for (n = 0; n < 4; n = n + 1) begin : words
        (* syn_ramstyle = "block_ram" *) reg [31:0] plain_ram [0:(64<<SLOT_BITS)-1];
        (* syn_ramstyle = "block_ram" *) reg [31:0] changes_ram [0:(64<<SLOT_BITS)-1];
        reg  [31:0] q_plain = 32'd0, q_changes = 32'd0;
        wire [SLOT_BITS+6:0] changes_at = n % 2 == 0 ? even_at : odd_at;
        always @(posedge clk) begin
            if (plain_put && plain_at[1:0] == n) plain_ram[plain_at[SLOT_BITS+7:2]] <= plain_word;
            if (changes_put[n % 2] && changes_at[0] == n / 2)
                changes_ram[changes_at[SLOT_BITS+6:1]] <= n % 2 == 0 ? even_word : odd_word;
        end
        always @(posedge clk_out) begin
            q_plain <= plain_ram[{slot, row}];
            q_changes <= changes_ram[{slot, row}];
        end
        assign plain[32*n +: 32] = q_plain;
        assign changes[32*n +: 32] = q_changes;
    end endgenerate

    wide_sender #(.SLOT_BITS(SLOT_BITS)) sender (
        .clk(clk_out), .restart(restart), .slot(slot), .row(row), .plain(plain), .changes(changes),
        .made(made), .sent(sent), .about(about), .code(code), .out_valid(out_valid),
        .out_data(out_data), .out_ready(out_ready), .idle(out_idle));

endmodule

`default_nettype wire
