// SPDX-License-Identifier: Apache-2.0
//
// Between the samples and the packer: a ring of 2^RING_BITS entries in block RAM that holds
// the samples before a trigger, and after it lets the packer fall behind for a while without
// a sample being lost.
//
// Before the trigger the ring keeps the newest `pre` samples and lets the older ones go: none
// of them reaches the packer. The trigger fires on the first sample that is `value` on the
// lines of `mask` and, if `edge` has a line set, differs on one of those lines from the sample
// before. Then the packer is told where the capture begins (its `skip`: the index of the
// oldest sample kept), takes the kept samples, is told just before the trigger's sample (its
// `trigger`: that sample starts a block, which says so), and then everything that comes. With
// `armed` low nothing is waited for: the capture begins with the first sample, unmarked. While
// it waits the window is `idle`, so a stop before the trigger ends the capture with an empty
// last block.
//
// After the trigger, a sample that finds the ring full is dropped and counted; the count goes
// into the ring as an entry of its own (bit 32 set) in the next clock without a sample in
// which there is room, and before any later sample. When the packer reaches it, it is told
// that many samples were dropped there (its `drop`). So drops reach the blocks at their place
// however far behind the packer is. Samples come at most every second clock (the core's
// divider), so there is always a clock for that entry.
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
    reg [32:0]          ring [0:DEPTH-1];
    reg [RING_BITS-1:0] wp = {RING_BITS{1'b0}};
    reg [RING_BITS-1:0] rp = {RING_BITS{1'b0}};
    wire [RING_BITS-1:0] used = wp - rp;            // written and not yet read
    wire                full = used == DEPTH - 1;

    // ---- writing ----
    reg [63:0] missed = 64'd0;          // dropped and not yet in the ring
    reg [31:0] before = 32'd0;          // the sample before, for an edge
    reg        have_before = 1'b0;
    reg [63:0] trigger_index = 64'd0;
    wire [31:0] piece = missed[63:32] != 32'd0 ? 32'hFFFF_FFFF : missed[31:0];
    wire write_sample = tick && missed == 64'd0 && !full;
    wire write_gap = !tick && missed != 64'd0 && !full;
    assign lost = tick && !write_sample;
    wire matches = ((sample ^ value) & mask) == 32'd0
                && (edge_lines == 32'd0 || (have_before && ((sample ^ before) & edge_lines) != 32'd0));

    // ---- reading: head, the one behind it, and a read under way ----
    reg [32:0] head = 33'd0;
    reg        head_v = 1'b0;
    reg [32:0] next = 33'd0;
    reg        next_v = 1'b0;
    reg        reading = 1'b0;          // the ring's output holds an entry in this clock
    reg [32:0] read_out = 33'd0;
    reg [63:0] head_index = 64'd0;      // the index of the head's sample, or of a gap's first
    reg        marked = 1'b0;           // the packer has been told of the trigger

    wire [RING_BITS+1:0] kept = used + head_v + next_v + reading;
    wire [RING_BITS:0]   keep = pre > MOST_PRE ? MOST_PRE : pre[RING_BITS:0];
    wire head_gap = head[32];
    wire at_trigger = armed && !marked && head_index == trigger_index;
    wire discard = state == WAIT && !fired && head_v && kept > keep;
    assign skip = state == BEGIN && head_index != 64'd0;
    assign drop = state == RUN && head_v && head_gap;
    assign trigger = state == RUN && head_v && !head_gap && at_trigger;
    assign in_valid = state == RUN && head_v && !head_gap && !at_trigger;
    assign in_sample = head[31:0];
    assign count = skip ? head_index : {32'd0, head[31:0]};
    assign idle = state == WAIT || (state == RUN && used == 0 && !head_v && !next_v && !reading
                                     && missed == 64'd0);
    wire pop = discard || (drop && cmd_ready) || (in_valid && in_ready);
    // Entries held after this clock, apart from a read now asked for: room for two.
    wire [1:0] held = head_v + next_v + reading - pop;
    wire issue = used != 0 && held < 2'd2;

    always @(posedge clk) begin
        if (write_sample || write_gap) ring[wp] <= write_sample ? {1'b0, sample} : {1'b1, piece};
        if (issue) read_out <= ring[rp];
    end

    always @(posedge clk) begin
        if (rst) begin
            state <= armed ? WAIT : BEGIN;
            fired <= !armed;
            wp <= {RING_BITS{1'b0}};
            rp <= {RING_BITS{1'b0}};
            missed <= 64'd0;
            have_before <= 1'b0;
            head_v <= 1'b0;
            next_v <= 1'b0;
            reading <= 1'b0;
            head_index <= 64'd0;
            marked <= 1'b0;
        end else begin
            // writing
            if (write_sample || write_gap) wp <= wp + 1'b1;
            if (write_gap) missed <= missed - {32'd0, piece};
            else if (lost) missed <= missed + 64'd1;
            if (tick) begin
                before <= sample;
                have_before <= 1'b1;
                if (!fired && write_sample && matches) begin
                    fired <= 1'b1;
                    trigger_index <= index;
                end
            end

            // reading
            if (issue) rp <= rp + 1'b1;
            reading <= issue;
            if (pop) begin
                head_index <= head_index + ((drop && !discard) ? {32'd0, head[31:0]} : 64'd1);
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
