// SPDX-License-Identifier: Apache-2.0
//
// Between the samples and the packer: a ring of 2^RING_BITS entries in block RAM that holds
// the samples before a trigger, and after it lets the packer fall behind for a while without
// a sample being lost.
//
// Before the trigger the ring keeps the newest `pre` samples and lets the older ones go: none
// of them reaches the packer. The trigger fires on the first sample that is `value` on the
// lines of `mask` and, if `edge` has a line set, differs on one of those lines from the sample
// before, and that has `pre` samples before it: a match sooner is passed over, so a capture
// always has the samples before its trigger that were asked for. Then the packer is told where the capture begins (its `skip`: the index of the
// oldest sample kept), takes the kept samples, is told just before the trigger's sample (its
// `trigger`: that sample starts a block, which says so), and then everything that comes. With
// `armed` low nothing is waited for: the capture begins with the first sample, unmarked. While
// it waits the window is `idle`, so a stop before the trigger ends the capture with an empty
// last block.
//
// After the trigger, a sample that finds the ring full is dropped and counted. An entry of the
// ring holds a sample and the count of samples dropped just before it, so the count goes in
// with the next sample that finds room, or on its own in a clock without a sample (at a stop
// it must not wait for one). When the packer reaches it, it is told that many samples were
// dropped there (its `drop`), then takes the sample. So drops reach the blocks at their place
// however far behind the packer is, and a sample can come in every clock.
//
// Once full, the ring drops samples until half of it is free again. Each drop ends the block
// the packer has in work, so taking a sample whenever one place came free would put a drop
// before nearly every sample and a sample in nearly every block, and the link could never
// catch up again (on a device at 100 MS/s it did not: a block for every few samples).
//
// The ring is read one entry ahead into a register (`head`) and one behind it, so that the
// packer can take a sample in every clock.

`default_nettype none

module sample_window #(
    parameter RING_BITS = 12
) (
    input  wire        clk,
    input  wire        rst,             // a start: empty, and the settings below are taken
    input  wire        tick,            // `sample` is due in this clock
    input  wire [31:0] sample,
    input  wire [63:0] index,           // the index of that sample
    input  wire        armed,           // wait for the trigger
    input  wire [31:0] mask,
    input  wire [31:0] value,
    input  wire [31:0] edge_lines,
    input  wire [15:0] pre,             // samples kept before the trigger's
    // to the packer
    output wire        in_valid,
    output wire [31:0] in_sample,
    input  wire        in_ready,
    output wire        skip,
    output wire        trigger,
    output wire        drop,
    output wire [63:0] count,           // for skip and drop
    input  wire        cmd_ready,
    output wire        idle,            // nothing waits for the packer
    output wire        lost,            // a sample is dropped in this clock
    output reg         fired = 1'b0
);

    localparam DEPTH = 1 << RING_BITS;
    localparam [RING_BITS:0] MOST_PRE = DEPTH - 8;

    localparam WAIT = 2'd0;     // for the trigger
    localparam BEGIN = 2'd1;    // telling the packer where the capture begins
    localparam RUN = 2'd2;
    reg [1:0] state = WAIT;

    // ---- the ring ----
    // an entry: [65] a sample in it, [64] samples dropped before it, [63:32] how many,
    // [31:0] the sample
    reg [65:0]          ring [0:DEPTH-1];
    reg [RING_BITS-1:0] wp = {RING_BITS{1'b0}};
    reg [RING_BITS-1:0] rp = {RING_BITS{1'b0}};
    wire [RING_BITS-1:0] used = wp - rp;            // written and not yet read
    wire                full = used == DEPTH - 1;

    // ---- writing ----
    reg [63:0] missed = 64'd0;          // dropped and not yet in the ring
    reg        none_missed = 1'b1;      // missed == 0, kept so as not to compare 64 bits each
                                        // clock on the way to the packer's commands
    reg [31:0] before = 32'd0;          // the sample before, for an edge
    reg        have_before = 1'b0;
    reg [63:0] trigger_index = 64'd0;
    reg [RING_BITS:0] taken = {(RING_BITS+1){1'b0}};   // samples since the start, up to `keep`
    // More than an entry's count can hold: an entry with the count alone, and the sample due
    // is dropped too (for that to happen the ring has to stay full for 43 s at 100 MS/s).
    wire        huge = missed[63:32] != 32'd0;
    wire [31:0] piece = huge ? 32'hFFFF_FFFF : missed[31:0];
    reg  dropping = 1'b0;               // full, and not yet half empty again
    wire refuse = full || dropping;
    wire write_sample = tick && !huge && !refuse;
    wire write_gap = !write_sample && !none_missed && !refuse;
    assign lost = tick && !write_sample;
    wire matches = ((sample ^ value) & mask) == 32'd0
                && (edge_lines == 32'd0 || (have_before && ((sample ^ before) & edge_lines) != 32'd0));

    // ---- reading: head, the one behind it, and a read under way ----
    reg [65:0] head = 66'd0;
    reg        head_v = 1'b0;
    reg [65:0] next = 66'd0;
    reg        next_v = 1'b0;
    reg        reading = 1'b0;          // the ring's output holds an entry in this clock
    reg [65:0] read_out = 66'd0;
    reg [63:0] head_index = 64'd0;      // the index of the head's sample, or of a gap's first
    reg        head_moved = 1'b0;       // head_index != 0: it only grows from 0 after a reset
    reg        at_index = 1'b0;         // head_index == trigger_index, worked out a clock ahead
    reg        marked = 1'b0;           // the packer has been told of the trigger

    wire [RING_BITS+1:0] kept = used + head_v + next_v + reading;
    wire [RING_BITS:0]   keep = pre > MOST_PRE ? MOST_PRE : pre[RING_BITS:0];
    wire                 filled = taken == keep;    // the samples before a trigger are there
    wire head_gap = head[64];           // told before the head's sample
    wire head_has = head[65];
    wire at_trigger = armed && !marked && at_index;
    wire discard = state == WAIT && !fired && head_v && kept > keep;
    assign skip = state == BEGIN && head_moved;
    assign drop = state == RUN && head_v && head_gap;
    assign trigger = state == RUN && head_v && !head_gap && head_has && at_trigger;
    assign in_valid = state == RUN && head_v && !head_gap && head_has && !at_trigger;
    assign in_sample = head[31:0];
    assign count = skip ? head_index : {32'd0, head[63:32]};
    assign idle = state == WAIT || (state == RUN && used == 0 && !head_v && !next_v && !reading
                                     && none_missed);
    wire told = drop && cmd_ready;
    // the head goes once nothing in it is left to hand on
    wire pop = discard || (told && !head_has) || (in_valid && in_ready);
    // Entries held after this clock, apart from a read now asked for: room for two.
    wire [1:0] held = head_v + next_v + reading - pop;
    wire issue = used != 0 && held < 2'd2;

    // The trigger's compare, 64 bits, would sit between the head's index and the packer's
    // commands. Instead the next clock's at_index is compared for each way the head can move
    // (it stays, it goes on by one, a gap's count is told), against the trigger's index as it
    // will be, and only the choice among the three waits for pop and told.
    wire        fire = tick && !fired && write_sample && matches && filled;
    wire [63:0] trigger_next = fire ? index : trigger_index;
    wire        stays_at = head_index == trigger_next;
    wire        one_on_at = head_index + 64'd1 == trigger_next;
    wire        told_at = head_index + {32'd0, head[63:32]} == trigger_next;

    always @(posedge clk) begin
        if (write_sample || write_gap) ring[wp] <= {write_sample, !none_missed, piece, sample};
        if (issue) read_out <= ring[rp];
    end

    always @(posedge clk) begin
        if (rst) begin
            state <= armed ? WAIT : BEGIN;
            fired <= !armed;
            wp <= {RING_BITS{1'b0}};
            rp <= {RING_BITS{1'b0}};
            missed <= 64'd0;
            none_missed <= 1'b1;
            dropping <= 1'b0;
            have_before <= 1'b0;
            taken <= {(RING_BITS+1){1'b0}};
            head_v <= 1'b0;
            next_v <= 1'b0;
            reading <= 1'b0;
            head_index <= 64'd0;
            head_moved <= 1'b0;
            at_index <= trigger_index == 64'd0;
            marked <= 1'b0;
        end else begin
            // writing
            if (write_sample || write_gap) wp <= wp + 1'b1;
            if (full) dropping <= 1'b1;
            else if (used < DEPTH / 2) dropping <= 1'b0;
            // A gap entry takes all that was missed, or the most it can (huge); what is left
            // is that, and the sample lost meanwhile.
            if (write_sample) begin
                missed <= 64'd0;
                none_missed <= 1'b1;
            end else if (write_gap) begin
                missed <= missed - {32'd0, piece} + {63'd0, lost};
                none_missed <= !huge && !lost;
            end else if (lost) begin
                missed <= missed + 64'd1;
                none_missed <= 1'b0;
            end
            if (tick) begin
                before <= sample;
                have_before <= 1'b1;
                if (write_sample && !filled) taken <= taken + 1'b1;
            end
            if (fire) begin
                fired <= 1'b1;
                trigger_index <= index;
            end

            // reading
            if (issue) rp <= rp + 1'b1;
            reading <= issue;
            if (told) head_index <= head_index + {32'd0, head[63:32]};
            else if (pop) head_index <= head_index + 64'd1;
            if (told ? head[63:32] != 32'd0 : pop) head_moved <= 1'b1;
            at_index <= told ? told_at : pop ? one_on_at : stays_at;
            if (told && head_has) head[64] <= 1'b0;   // the sample stays, told of
            if (pop) begin
                if (next_v) begin
                    head <= next;
                    next_v <= reading;
                    if (reading) next <= read_out;
                end else begin
                    head_v <= reading;
                    if (reading) head <= read_out;
                end
            end else if (reading) begin
                if (!head_v) begin
                    head <= read_out;
                    head_v <= 1'b1;
                end else begin
                    next <= read_out;
                    next_v <= 1'b1;
                end
            end

            case (state)
                WAIT: if (fired) state <= BEGIN;
                BEGIN: if (!skip || cmd_ready) state <= RUN;
                default: if (trigger && cmd_ready) marked <= 1'b1;
            endcase
        end
    end

endmodule

`default_nettype wire
