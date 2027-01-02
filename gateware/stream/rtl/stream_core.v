// SPDX-License-Identifier: Apache-2.0
//
// The part of the stream design that every capture design shares: it takes a sample at a fixed
// rate from the first credit on, packs the samples into the blocks of the packed stream
// (gateware/packer) and sends one block in each frame over the link to the MCU, a frame for
// every credit. What is sampled is the top's: `sample` is taken in each clock in which `tick`
// is high, and `index` is the index of that sample. stream_top.v feeds it a test pattern,
// gateware/inputs the analyser's inputs.
//
// The samples go through a window (sample_window.v): a ring in block RAM that keeps the samples
// before a trigger and lets the packer fall behind for a while. A sample that finds the ring
// full is dropped and counted, and the packer is told at that place: the blocks then say where
// samples are missing and how many. With a trigger set, the capture holds the samples kept
// before it and everything after, and the block that starts with the trigger's sample says so. When no block has ended for 2^FLUSH_BITS clocks (1.3 ms at 100 MHz), the block in work
// is sent as it is: lines that stand still would otherwise keep a block of runs from ending for
// minutes.
//
// Two clocks. The samples, the packer and the filling of the two block buffers run on the
// sampling clock, `clk_sample`: 100 MHz from the FPGA's PLL in the designs (sample_clock.v),
// the oscillator in the simulations. Until `clk_sample_ready` (the PLL's lock) that side is
// held in reset. The link runs on `link_clk`: with MCU_CLOCK = 1 (the default) the
// clock the MCU's HSPI block puts out on its HTCLK line, 120 MHz with our firmware and running
// only while the block is on; with MCU_CLOCK = 0 the board's 50 MHz oscillator, as in the
// send design. The
// sender makes the link's clock from it at half its rate: 60 MHz or 25 MHz. With HALF = 0 the
// link's clock is the MCU's own, 120 MHz, a word in each of its periods: the clock goes back
// to the MCU inverted through an output register of the I/O that works on both edges
// (GTP_OSERDES, ODDR: low while `link_clk` is high), and the request, valid, the words and the
// data lines' drive through registers of the same kind, so that all of them change where the
// clock to the MCU falls and none depends on a path in here. The buffers are
// where the two meet: each has a flag in each clock, a toggle, that says it was filled or
// emptied, and each side sees the other's through two registers, so it only ever sees a
// buffer full or empty later than it became so, never sooner.
//
// The data lines are driven only while a frame's words go out. The frame's 26 free header
// bits hold the count of frames sent, from 0.
//
// Settings come from the MCU, as frames the other way (with SETTINGS = 1, which needs the link
// on the MCU's clock): its 26 free bits say what the frame is, its payload words carry the
// values (devices/fnirsi-dla/protocol, `fpga_settings`, has the same):
//     1, start: word 0 the sampling clock's clocks per sample (0: DIVIDE; bits 23:0, 1 or
//         more) and the channels in a sample (bits 25:24: 0 all 32, 1 the first 16, 2 the
//         first 8), word 1 the top's word, and for a trigger words 2 to 5: the lines that must
//         match, their values, the lines of which one must change, and the samples kept
//         before (16 bits). Without words 2 to 5, or with no line in either, no trigger: the
//         capture begins with the first sample.
//         Everything starts again: no frame owed, the count of frames and the frame's number
//         at 0, both buffers empty, the packer from its first block, the sample index at 0.
//         Sampling begins at the next credit.
//     2, stop: no more samples; the block in work goes out as the capture's last.
//     3, describe (with REPORT = 1): the payload is ignored; the next credit gets the design's
//         report as a frame of its own (devices/fnirsi-dla/protocol, `design`), before any
//         block, and the count of frames does not move for it. The report is the top's, as
//         words (`report_uncalibrated`, `report_calibrated`, the latter while `mem_ok` holds,
//         word 0 in the lowest bits), `report_last` + 1 of them. A describe while one is
//         owed is one report. Its credit does not begin sampling.
// With FRAMES = 1 (gateware/fast's builds with the modes) the top sees every frame of the MCU too,
// as the receiver gives it, on the link's clock (`frame_clk`): the payload words with their place
// (`frame_put`, 7 bits of place, so that a trigger table's 69 words are told apart), then what the
// frame was (`frame_done`). It takes the frames with other free bits than the three above, and its
// six status words (`status`) follow the report in the report's frame. With FRAMES = 0 the outputs
// are low and the receiver counts only the places the core keeps.
// Others, and frames whose CRC is wrong, change nothing. A frame from the MCU is taken only
// while no frame of ours is under way; a frame of ours that is asked for at the moment the
// MCU asks gives way to it and goes later (hspi_sender's `yield`).
//
// The light: blue, on and off about every 0.7 s, shows that the design is loaded; green for
// a moment after a frame went out; red for about 0.3 s after samples were dropped.
//
// With MEMORY = 1 every block goes through a FIFO in the board's DDR3 between the packer and
// the two buffers (gateware/memory/README.md, "The shape", step 3): the packer's words, four
// to a word of the FIFO (the first in the low bits), go to the `mem_` ports of a ddr3_fifo
// that runs on the sampling clock, and the FIFO's words fill the buffers as the packer did. A
// block is 256 words, 64 of the FIFO's. The FIFO is offered a whole block at a time, from a
// stage of two: offered a word every fourth clock, its controller turned between writing and
// reading after nearly every word and wrote too slowly for 100 MS/s. A start empties the FIFO
// and the stage before it is done.
//
// With BYPASS = 1 as well, a block goes straight from the stage into a buffer, past the
// memory, when it is whole in the stage while the FIFO is empty and the buffer to fill is
// empty too, with nothing on its way into it ("The shape": the way past the memory). The stage
// has one way out, so the block after it waits until it has gone, 256 clocks, for which the
// stage has just the room at two words a clock. A block that finds the FIFO holding anything,
// or no buffer free, goes into the memory, and so does every one after it until the FIFO has
// been read out: the order of the blocks stays. While the memory is not there (`mem_ok` low:
// not calibrated yet, or never) every block goes straight and waits in the stage for a free
// buffer, as the packer waits for one without the memory, and a start does not wait for it.
//
// With WORDS = 1 the top makes the blocks itself and the window and the packers stand idle
// (gateware/fast: several samples in each clock, more than the window and the packers take).
// The top's blocks come word by word on the `blk_` ports, as a packer's would, and fill the
// two buffers. The core tells the top when to sample (`run`, from the first credit after a
// start until a stop), when everything starts again (`restart`) and when the capture's last
// block is due (`ending`, a clock long, once the top says with `blk_idle` that it holds no
// more samples). A start waits for `blk_idle` too before it lets the top sample again. A start
// of 9 words or more carries a lane map in words 6 to 8 (devices/fnirsi-dla/docs/
// packed-stream.md, "Which input each lane is"): `lane_words`, with `lanes_given`; 0 and low
// without one. `blk_lost` lights red as the window's drops do. The start's rate, channels and
// trigger are the top's to read or not (word 0 whole as `start_word`, gateware/fast's modes);
// the core's own divider is not used. With WORDS = 0
// (every design before gateware/fast) none of these ports is looked at and the outputs stay
// low.
//
// With WIDE = 1 (with MEMORY = 1 and WORDS = 1) the top's blocks come 128 bits a clock on the `row_`
// ports instead, 64 rows a block, straight into the stage (gateware/packer/rtl/wide_packer.v). The way
// past the memory takes 256 clocks for a block, and the fastest modes make one in 200. So a block may
// not go past it right behind another: one that waited meanwhile finds the last word of the block
// before still on its way into the buffer, which is then not free (`buffer_free`), and goes into the
// memory, 64 clocks, as do those after it until the FIFO has been read out. What is for this is there only
// where the macro WIDE_PATH is defined: the unused ports alone gave the other designs another bitstream.

`default_nettype none

module stream_core #(
    parameter DIVIDE = 100,     // a sample every DIVIDE clocks of `clk_sample`, 1 or more
    parameter MCU_CLOCK = 1,    // 1: the link on the MCU's clock; 0: on the oscillator
    parameter HALF = 1,         // half a period of the link's clock, in clocks of `link_clk`; 0: `link_clk` itself
    // With HALF = 0: 1: the I/O's output registers (above); 0: plain logic with the same
    // edges, for the simulator, which has no model of them.
    parameter IO_REGISTERS = 1,
    parameter TICK_BITS = 25,   // the light: red lasts 2^TICK_BITS clocks of `clk_sample`
    parameter FLUSH_BITS = 17,  // a block goes out at the latest after 2^FLUSH_BITS clocks
    // 1: between frames the data lines show the design's state (`probe` below) instead of
    // being let go, for `dla_fw hspi lines`. The MCU only reads them, so nothing fights.
    // 2: the same with the top's word, `top_probe`. With the link's output registers (HALF = 0)
    // the word goes through them, so it stays as it was last taken while the link's clock
    // stands still.
    parameter PROBE = 0,
    // 1: take settings from the MCU (above). Only with the link on the MCU's clock.
    parameter SETTINGS = 1,
    parameter RING_BITS = 12,   // the window: 2^RING_BITS samples
    parameter MEMORY = 0,       // 1: the blocks go through the memory's FIFO (above)
    parameter BYPASS = 1,       // with MEMORY: 1: past the memory while it is empty (above)
    parameter WORDS = 0,        // 1: the top makes the blocks (above); not with MEMORY
`ifdef WIDE_PATH
    parameter WIDE = 0,         // 1, with MEMORY and WORDS: they come 128 bits a clock (above)
`endif
    parameter REPORT = 0,       // 1: answer a describe frame with the top's report (above)
    parameter FRAMES = 0        // 1: the MCU's frames to the top too, its status after the report (above)
) (
    input  wire        clk_50m,
    input  wire        clk_sample,
    input  wire        clk_sample_ready,
    // What the MCU sends: its clock, its request and valid for its frames, its ready for our
    // frames, and the credit line.
    input  wire [4:0]  from_mcu,
    // What we send: the clock, the request, valid, and our ready for the MCU's frames.
    output wire [3:0]  to_mcu,
    inout  wire [31:0] mcu_data,
    output wire        led_red_n,
    output wire        led_green_n,
    output wire        led_blue_n,
    // The sample taken in this clock if `tick` is high, and its index from 0.
    input  wire [31:0] sample,
    output wire        tick,
    output wire [63:0] index,
    // The top's word of the latest start, and whether a start has come since the design was
    // loaded: until then the top goes by its parameters. In the sampling clock.
    output reg  [31:0] setting = 32'd0,
    output reg         setting_given = 1'b0,
    // The memory's FIFO (gateware/memory/rtl/ddr3_fifo.v), on the sampling clock; with
    // MEMORY = 0 unused. `mem_empty`: nothing in it, nor on its way out. `mem_ok`: it can be
    // used (calibrated); looked at only with BYPASS = 1, without which every block waits for it.
    output wire         mem_wr_valid,
    output wire [127:0] mem_wr_data,
    input  wire         mem_wr_ready,
    input  wire         mem_rd_valid,
    input  wire [127:0] mem_rd_data,
    output wire         mem_rd_ready,
    input  wire         mem_empty,
    input  wire         mem_ok,
    // With WORDS = 1 (above), on the sampling clock; with WORDS = 0 unused, and may be left
    // unconnected.
    output wire         run,
    output wire         restart,
    output wire         ending,
    output reg  [95:0]  lane_words = 96'd0,
    output reg          lanes_given = 1'b0,
    // the latest start's word 0 as it came (0 for a start without it): its rate, channels and,
    // for gateware/fast, the sample times a sample holds (bits 27:26)
    output reg  [31:0]  start_word = 32'd0,
    // the latest start's word 9 as it came (0 for a start of fewer words): gateware/fast's test
    // pattern builds read their pattern from it
    output reg  [31:0]  start_more = 32'd0,
    output reg  [31:0]  start_lanes_used = 32'd0,   // and its word 10: the lanes in use, a bit each, 0 for all
    output reg          start_waits = 1'b0,     // and its word 11's bit 0: wait for the trigger table's trigger
    input  wire         blk_valid,
    input  wire [31:0]  blk_word,
    input  wire         blk_end,
    output wire         blk_ready,
    input  wire         blk_idle,
    input  wire         blk_lost,
`ifdef WIDE_PATH
    // With WIDE = 1 (above), on the sampling clock.
    input  wire         row_valid,
    input  wire [127:0] row_data,
    output wire         row_ready,
`endif
    // With PROBE = 2 the word the data lines show between frames; else unused, and may be left
    // unconnected.
    input  wire [31:0]  top_probe,
    // With REPORT = 1 the report (above), constants; else unused, and may be left unconnected.
    input  wire [32*64-1:0] report_uncalibrated,
    input  wire [32*64-1:0] report_calibrated,
    input  wire [5:0]   report_last,
    // With FRAMES = 1 (above), all on `frame_clk`; else unused, and may be left unconnected.
    output wire         frame_clk,
    output wire         frame_put,
    output wire [6:0]   frame_put_at,
    output wire [31:0]  frame_put_word,
    output wire         frame_done,
    output wire         frame_good,
    output wire [25:0]  frame_user,
    output wire [10:0]  frame_words,
    input  wire [32*6-1:0] status
);

    wire clk = clk_sample;
    // The MCU's frames: the first payload words are kept, then the CRC: 7 places, or 15 with
    // WORDS for the lane map in words 6 to 8.
    localparam KEEP_BITS = WORDS != 0 ? 4 : 3;
    // The places the receiver counts: with FRAMES those of the longest frame the top takes.
    localparam PLACE_BITS = FRAMES != 0 ? 7 : KEEP_BITS;
    wire link_clk = MCU_CLOCK != 0 ? from_mcu[0] : clk_50m;
    wire mcu_request = from_mcu[1];
    wire mcu_valid = from_mcu[2];
    wire mcu_ready = from_mcu[3];
    wire credit_pin = from_mcu[4];

    // The packer's registers have no values of their own: it is held in reset for the
    // design's first 16 clocks once the sampling clock is good.
    reg [3:0] reset_left = 4'hF;
    wire      rst = reset_left != 4'h0;

    // =====================================================================================
    // The sampling side: samples, packer, filling the buffers
    // =====================================================================================

    // Sampling starts at the first credit after the design was loaded or a start came. The
    // link's side sees both in the order they came and says so with a toggle, `go`, which
    // crosses after the start's own: a credit right behind a start is not lost to it.
    reg       go;                       // the link's side's, below
    reg       go_met = 1'b0;
    reg       go_seen = 1'b0;
    reg       go_done = 1'b0;
    reg       running = 1'b0;

    // A start from the link's side: its toggle, seen through two registers, and the settings
    // that came with it, which do not change while the toggle crosses. The toggle back says
    // the start is done.
    reg        restart_asked;           // the link's side's, below
    reg        restart_met = 1'b0;
    reg        restart_seen = 1'b0;
    reg        restart_done = 1'b0;
    reg        restarting_here = 1'b0;
    reg [23:0] start_divide;            // the link's side's
    reg [1:0]  start_channels;          // the link's side's
    reg [5:0]  start_high;              // the link's side's: word 0's bits 31:26
    // The packer in use: 0 for 8 channels, 1 for 16, 2 for 32 (as the blocks' flags say).
    reg [1:0]  width_code = 2'd2;
    reg [31:0] start_setting;           // the link's side's
    reg [31:0] start_tenth;             // the link's side's: word 9
    reg [31:0] start_eleventh;          // word 10
    reg        start_wait;              // and word 11's bit 0
    reg [31:0] start_mask;              // the link's side's, and the three below
    reg [31:0] start_value;
    reg [31:0] start_edge;
    reg [15:0] start_pre;
    reg [95:0] start_lanes;             // the link's side's: the lane map, or 0
    reg        armed_trigger = 1'b0;
    reg [31:0] trigger_mask = 32'd0;
    reg [31:0] trigger_value = 32'd0;
    reg [31:0] trigger_edge = 32'd0;
    reg [15:0] trigger_pre = 16'd0;
    reg        stop_asked;              // the link's side's
    reg        stop_met = 1'b0;
    reg        stop_seen = 1'b0;
    reg        stop_done = 1'b0;
    reg        finishing = 1'b0;        // the packer is yet to be told to finish

    reg [23:0] divide = DIVIDE;
    // divide less one, set with it: tick is then a compare alone (with the subtraction in it,
    // the path from divide to the window's count of dropped samples was too long at 100 MHz)
    reg [23:0] divide_last = DIVIDE - 1;
    reg [23:0] divider = 24'd0;
    assign     tick = running && divider == divide_last;
    wire [23:0] divide_asked = start_divide == 24'd0 ? DIVIDE : start_divide;
    reg [63:0] next_index = 64'd0;      // the index of the sample that is due
    assign     index = next_index;

    wire        in_ready;
    wire        cmd_ready;
    wire        win_valid;
    wire [31:0] win_sample;
    wire        win_skip;
    wire        win_trigger;
    wire        win_drop;
    wire [63:0] win_count;
    wire        win_idle;
    wire        win_lost;
    wire        win_fired;
    wire        win_command = win_skip || win_trigger || win_drop;
    // After a stop, once the window has handed on everything (with WORDS, once the top holds
    // no more samples).
    wire finish = finishing && (WORDS != 0 ? blk_idle : win_idle && cmd_ready) && !rst;
    // Clocks since a block ended; when they run out, the block in work goes. Not with WORDS:
    // the top's samples come in every clock.
    reg [FLUSH_BITS-1:0] quiet = {FLUSH_BITS{1'b0}};
    wire flush = WORDS == 0 && &quiet && running && !finishing && !win_command && cmd_ready && !rst;
    assign run = WORDS != 0 && running;
    assign restart = WORDS != 0 && (rst || restarting_here);
    assign ending = WORDS != 0 && finish;

    sample_window #(
        .RING_BITS(RING_BITS)
    ) window (
        .clk(clk),
        .rst(rst),
        .tick(WORDS == 0 && tick),
        .sample(sample),
        .index(next_index),
        .armed(armed_trigger),
        .mask(trigger_mask),
        .value(trigger_value),
        .edge_lines(trigger_edge),
        .pre(trigger_pre),
        .in_valid(win_valid),
        .in_sample(win_sample),
        .in_ready(in_ready),
        .skip(win_skip),
        .trigger(win_trigger),
        .drop(win_drop),
        .count(win_count),
        .cmd_ready(cmd_ready && !finish && !flush),
        .idle(win_idle),
        .lost(win_lost),
        .fired(win_fired)
    );

    // The two buffers of 256 words. `filled[b]` turns over when buffer b has been filled,
    // `emptied[b]` (on the link's side) when it has gone out: b is full while they differ.
    wire        out_valid;
    wire [63:0] out_word;                // with the memory two words, else one (the low half)
    wire        out_end;
    reg  [31:0] blocks [0:511];
    reg         fill = 1'b0;            // the buffer being filled
    reg  [7:0]  fill_at = 8'd0;
    reg  [1:0]  filled = 2'b00;
    reg  [1:0]  emptied;                // the link's side's, below
    reg  [1:0]  emptied_met = 2'b00;
    reg  [1:0]  emptied_seen = 2'b00;
    wire [1:0]  full_here = filled ^ emptied_seen;
    // With the memory: the packer's words, two in a clock, gathered four to a word for the
    // FIFO (`gather`, the first two; the next two make the word, into the stage), and the
    // FIFO's words given out four times a word into the buffers (`giving`, words of it left:
    // `give_left`). Two in a clock let the packer keep up with a sample in every clock where
    // every sample differs: a block holds 250 of them, and is 256 words.
    reg  [63:0]  gather = 64'd0;
    reg          gather_at = 1'b0;
    // With WORDS the top's words come one at a time: three gathered, the fourth makes the word.
    reg  [95:0]  gather_three = 96'd0;
    reg  [1:0]   gather_n = 2'd0;
    // the stage: two blocks of the FIFO's words, written as gathered, offered a block at once.
    // Read a clock ahead, into `staged_word`, so that it can be a block RAM: as distributed
    // RAM its 1,167 cells crowded the placement of the designs with the memory.
    reg  [127:0] stage [0:127];
    reg  [127:0] staged_word = 128'd0;
    reg  [7:0]   stage_in = 8'd0;           // words gathered into it, and offered from it
    reg  [7:0]   stage_out = 8'd0;
    wire [7:0]   staged = stage_in - stage_out;
    // offering: from the first word of a block once all 64 are there, until its last is taken
    reg          offering = 1'b0;
    // straight: the block at the stage's way out goes into the buffer instead, from its first
    // word until its last is taken, a word every four clocks. It is chosen only for a buffer
    // that is empty with nothing on its way into it, which the block fills exactly, so it
    // never has to wait once begun.
    reg          straight = 1'b0;
    reg  [127:0] giving = 128'd0;
    reg  [2:0]   give_left = 3'd0;
    assign mem_wr_valid = MEMORY != 0 && offering;
    assign mem_wr_data = staged_word;
    // the word offered next: the one after, once this one is taken
    wire         buffer_free = !full_here[fill] && fill_at == 8'd0 && give_left == 3'd0;
    wire         may_straight = BYPASS != 0 && (!mem_ok || mem_empty) && buffer_free;
    wire         straight_take = straight && give_left <= 3'd1;
    wire [7:0]   stage_next = stage_out
                              + ((mem_wr_valid && mem_wr_ready) || straight_take ? 8'd1 : 8'd0);
    // While a start is done the FIFO is emptied: its words are taken and dropped.
    assign mem_rd_ready = MEMORY != 0
                          && (restarting_here || give_left == 3'd0 && !rst && !full_here[fill]);
    wire        out_ready = MEMORY != 0
                            ? !rst && !restarting_here && staged != 8'd128
                            : !rst && !full_here[fill];

    // One packer for each width; the start chooses one, the others are held in reset. Fewer
    // channels put more samples in a block: 250 to 1,000 when every sample differs.
    wire [2:0]  each_in_ready;
    wire [2:0]  each_cmd_ready;
    wire [2:0]  each_out_valid;
    wire [2:0]  each_out_end;
    wire [63:0] each_out_word [0:2];
    assign in_ready = each_in_ready[width_code];
    assign cmd_ready = each_cmd_ready[width_code];
    // With WORDS the top's blocks instead (the packers get no samples and stay empty).
    assign out_valid = WORDS != 0 ? blk_valid : each_out_valid[width_code];
    assign out_end = WORDS != 0 ? blk_end : each_out_end[width_code];
    assign out_word = WORDS != 0 ? {32'd0, blk_word} : each_out_word[width_code];
    assign blk_ready = WORDS != 0 && out_ready;
`ifdef WIDE_PATH
    assign row_ready = WIDE != 0 && out_ready;
`endif

    genvar w;
    generate
        for (w = 0; w < 3; w = w + 1) begin : packers
            localparam WIDTH = 8 << w;
            wire chosen = width_code == w;
            wire [32*(MEMORY != 0 ? 2 : 1)-1:0] word;
            assign each_out_word[w] = word;
            packed_encoder #(
                .WIDTH(WIDTH),
                .DOUBLE(MEMORY != 0 ? 1 : 0)
            ) packer (
                .clk(clk),
                .rst(rst || !chosen),
                .in_valid(win_valid && chosen),
                .in_sample(win_sample[WIDTH-1:0]),
                .in_ready(each_in_ready[w]),
                .finish(finish && chosen && WORDS == 0),
                .flush(flush && chosen),
                .skip(win_skip && chosen),
                .trigger(win_trigger && chosen),
                .drop(win_drop && chosen),
                .drop_count(win_count),
                .cmd_ready(each_cmd_ready[w]),
                .out_valid(each_out_valid[w]),
                .out_word(word),
                .out_end(each_out_end[w]),
                .out_ready(out_ready && chosen)
            );
        end
    endgenerate

    reg [TICK_BITS:0]   counter = {(TICK_BITS + 1) {1'b0}};
    reg [TICK_BITS-1:0] red_left = {TICK_BITS{1'b0}};

    always @(posedge clk) begin
        if (!clk_sample_ready) reset_left <= 4'hF;
        else if (rst) reset_left <= reset_left - 4'h1;

        go_met <= go;
        go_seen <= go_met;
        if (go_seen != go_done && !rst && !restarting_here && restart_seen == restart_done) begin
            go_done <= go_seen;
            running <= 1'b1;
        end

        if (running) divider <= tick ? 24'd0 : divider + 24'd1;
        if (tick) next_index <= next_index + 64'd1;
        if (finish) finishing <= 1'b0;
        if (flush || (out_valid && out_ready && out_end) || !running) quiet <= {FLUSH_BITS{1'b0}};
        else if (!(&quiet)) quiet <= quiet + 1'b1;

        emptied_met <= emptied;
        emptied_seen <= emptied_met;
        // The packer's words into the buffer being filled; a whole block turns it over.
        if (MEMORY == 0 && out_valid && out_ready) begin
            blocks[{fill, fill_at}] <= out_word[31:0];
            fill_at <= fill_at + 8'd1;
            if (out_end) begin
                fill_at <= 8'd0;
                fill <= !fill;
                filled[fill] <= !filled[fill];
            end
        end
        // With the memory: the packer's words four to a word of the FIFO, and the FIFO's words
        // into the buffers, a word of the buffer a clock; 256 of them turn it over.
        if (MEMORY != 0) begin
            // Each clock the word to offer next is read; while a block is offered its words
            // are all written already, and when the next block is offered, it has been read
            // since its last word came.
            staged_word <= stage[(rst || restarting_here) ? 7'd0 : stage_next[6:0]];
`ifdef WIDE_PATH
            if (WIDE != 0) begin
                if (row_valid && row_ready) begin
                    stage[stage_in[6:0]] <= row_data;
                    stage_in <= stage_in + 8'd1;
                end
            end else
`endif
            if (WORDS != 0) begin
                // the top's words, one in a clock at most: four to a word of the FIFO
                if (out_valid && out_ready) begin
                    gather_n <= gather_n + 2'd1;
                    if (gather_n == 2'd3) begin
                        stage[stage_in[6:0]] <= {out_word[31:0], gather_three};
                        stage_in <= stage_in + 8'd1;
                    end else begin
                        gather_three <= {out_word[31:0], gather_three[95:32]};
                    end
                end
            end else if (out_valid && out_ready) begin
                gather_at <= !gather_at;
                if (gather_at) begin
                    stage[stage_in[6:0]] <= {out_word, gather};
                    stage_in <= stage_in + 8'd1;
                end else begin
                    gather <= out_word;
                end
            end
            if (mem_wr_valid && mem_wr_ready) begin
                stage_out <= stage_out + 8'd1;
                if (stage_out[5:0] == 6'd63) offering <= 1'b0;
            end else if (straight_take) begin
                stage_out <= stage_out + 8'd1;
                if (stage_out[5:0] == 6'd63) straight <= 1'b0;
            end else if (!offering && !straight && staged >= 8'd64) begin
                if (may_straight) straight <= 1'b1;
                else if (BYPASS == 0 || mem_ok) offering <= 1'b1;
            end
            // not while a start is done: a word taken in the clock in which it came would
            // otherwise land in the cleared buffer and put every block after it a word off
            if (give_left != 3'd0 && !restarting_here) begin
                blocks[{fill, fill_at}] <= giving[31:0];
                giving <= giving >> 32;
                give_left <= give_left - 3'd1;
                fill_at <= fill_at + 8'd1;
                if (fill_at == 8'd255) begin
                    fill <= !fill;
                    filled[fill] <= !filled[fill];
                end
            end
            if (mem_rd_valid && mem_rd_ready && !restarting_here) begin
                giving <= mem_rd_data;
                give_left <= 3'd4;
            end
            // a word past the memory, in the clock in which the last quarter of the one before
            // goes into the buffer, or when none is under way
            if (straight_take && !restarting_here) begin
                giving <= staged_word;
                give_left <= 3'd4;
            end
            if (rst || restarting_here) begin
                gather_at <= 1'b0;
                gather_n <= 2'd0;
                stage_in <= 8'd0;
                stage_out <= 8'd0;
                offering <= 1'b0;
                straight <= 1'b0;
                give_left <= 3'd0;
            end
        end

        // A stop: no more samples, and the block in work goes out.
        stop_met <= stop_asked;
        stop_seen <= stop_met;
        if (stop_seen != stop_done) begin
            stop_done <= stop_seen;
            if (running) finishing <= 1'b1;
            running <= 1'b0;
        end

        // A start: everything as when the design was loaded, with the new settings. The link's
        // side sends nothing meanwhile, so the buffers are made empty by taking its flags over;
        // the toggle back goes once the packer is out of its reset.
        restart_met <= restart_asked;
        restart_seen <= restart_met;
        if (restart_seen != restart_done && !restarting_here) begin
            restarting_here <= 1'b1;
            reset_left <= 4'hF;
            running <= 1'b0;
            finishing <= 1'b0;
            divider <= 24'd0;
            next_index <= 64'd0;
            fill <= 1'b0;
            fill_at <= 8'd0;
            divide <= divide_asked;
            width_code <= start_channels == 2'd1 ? 2'd1 : start_channels == 2'd2 ? 2'd0 : 2'd2;
            divide_last <= divide_asked - 24'd1;
            setting <= start_setting;
            setting_given <= 1'b1;
            armed_trigger <= start_mask != 32'd0 || start_edge != 32'd0;
            trigger_mask <= start_mask;
            trigger_value <= start_value;
            trigger_edge <= start_edge;
            trigger_pre <= start_pre;
            lane_words <= start_lanes;
            lanes_given <= start_lanes != 96'd0;
            start_word <= WORDS != 0 ? {start_high, start_channels, start_divide} : 32'd0;
            start_more <= WORDS != 0 ? start_tenth : 32'd0;
            start_lanes_used <= WORDS != 0 ? start_eleventh : 32'd0;
            start_waits <= WORDS != 0 && start_wait;
        end else if (restarting_here && !rst
                     && (MEMORY == 0 || mem_empty || BYPASS != 0 && !mem_ok)
                     && (WORDS == 0 || blk_idle)) begin
            restarting_here <= 1'b0;
            restart_done <= restart_seen;
        end
        if (rst) filled <= emptied_seen;

        counter <= counter + 1'b1;
        if (win_lost || WORDS != 0 && blk_lost) red_left <= {TICK_BITS{1'b1}};
        else if (red_left != {TICK_BITS{1'b0}}) red_left <= red_left - 1'b1;
    end

    // =====================================================================================
    // The link's side: credits, the sender, emptying the buffers
    // =====================================================================================

    reg       credit_met = 1'b0;
    reg       credit_now = 1'b0;
    reg       credit_before = 1'b0;
    reg [1:0] settled = 2'd0;
    wire      credit = (settled == 2'd3) && (credit_now != credit_before);
    reg [7:0] owed = 8'd0;

    initial emptied = 2'b00;
    reg  [1:0]  filled_met = 2'b00;
    reg  [1:0]  filled_seen = 2'b00;
    wire [1:0]  full_there = filled_seen ^ emptied;
    reg         empty_next = 1'b0;      // the buffer that goes out next

    wire        idle;
    wire        sent;
    wire [9:0]  word_index;
    reg  [31:0] word = 32'd0;
    reg  [25:0] frames = 26'd0;
    wire        withdrawn;

    // ---- the MCU's frames ----
    wire        rx_busy;
    wire        rx_ready;
    wire        rx_put;
    wire [PLACE_BITS-1:0] rx_put_at;
    wire [31:0] rx_put_word;
    wire [31:0] data_in;                // the data lines as they are read
    wire        rx_done;
    wire        rx_good;
    wire [3:0]  rx_number;
    wire [25:0] rx_user;
    wire [10:0] rx_words;
    reg  [31:0] got [0:(1 << KEEP_BITS) - 1];
    // The receiver's words, and what its frame was, a clock later: at the link's 120 MHz the
    // way from the receiver to the settings in one clock was too long (0.12 ns short). The
    // order stays: a frame's last word is put before its end is told.
    reg         put_late = 1'b0;
    reg  [KEEP_BITS-1:0] put_at_late = {KEEP_BITS{1'b0}};
    reg  [31:0] put_word_late = 32'd0;
    reg         start_came = 1'b0;          // a good frame with user 1 ended a clock ago
    reg         stop_came = 1'b0;           // with user 2
    reg  [6:0]  start_words = 7'd0;         // {11 or more, 12 or more, 10 or more, 9 or more, 6 or more, 2 or more, 1 or more} words
    initial restart_asked = 1'b0;
    initial stop_asked = 1'b0;
    initial start_divide = 24'd0;
    initial start_channels = 2'd0;
    initial start_high = 6'd0;
    initial start_tenth = 32'd0;
    initial start_eleventh = 32'd0;
    initial start_wait = 1'b0;
    initial start_setting = 32'd0;
    initial start_mask = 32'd0;
    initial start_value = 32'd0;
    initial start_edge = 32'd0;
    initial start_pre = 16'd0;
    initial start_lanes = 96'd0;
    reg         restart_back_met = 1'b0;
    reg         restart_back = 1'b0;
    // From a start until the oscillator's side says it is done: nothing goes out. A start that
    // comes meanwhile is done after it (`start_again`): its toggle would undo the first one's.
    reg         start_again = 1'b0;
    wire        restarting = restart_asked != restart_back || start_again;
    reg         zero = 1'b0;            // the sender's number back to 0
    initial go = 1'b0;
    reg         armed = 1'b1;           // the next credit starts sampling
    // That credit came while a start was being done, which with the memory lasts until the FIFO
    // is empty: `go` turns over after it, and not at all if a stop comes first. Told at once, the
    // other side would do the stop before the go, and sample on.
    reg         go_later = 1'b0;

    // Not in the clock in which `sent` is high: the buffer is let go in that one. Not while
    // the MCU asks or sends, nor in the clock in which its frame ends: that frame may be a
    // start.
    reg         describe_came = 1'b0;       // with user 3
    reg         report_owed = 1'b0;         // a describe came, its report has not gone
    reg         reporting = 1'b0;           // the frame under way is the report
    reg  [1:0]  calibrated_met = 2'b00;     // `mem_ok`, taken over on the link's clock
    reg  [31:0] report_word = 32'd0;
    wire        link_free = idle && !sent && owed != 8'd0 && !rx_busy && !rx_done && !start_came
                        && !stop_came && !describe_came && !zero;
    // The report goes before any block: a describe comes while nothing is captured.
    wire        start_report = REPORT != 0 && link_free && report_owed;
    wire        start = link_free && !start_report && full_there[empty_next] && !restarting;
    wire        start_any = start || start_report;

    hspi_receiver #(
        .KEEP_BITS(PLACE_BITS)
    ) receiver (
        .clk(link_clk),
        .allow(SETTINGS != 0 && idle && !start_any),
        .busy(rx_busy),
        .mcu_request(SETTINGS != 0 && mcu_request),
        .mcu_valid(mcu_valid),
        .mcu_data(data_in),
        .ready(rx_ready),
        .put(rx_put),
        .put_at(rx_put_at),
        .put_word(rx_put_word),
        .done(rx_done),
        .good(rx_good),
        .number(rx_number),
        .user(rx_user),
        .words(rx_words)
    );
    assign frame_clk = FRAMES != 0 ? link_clk : 1'b0;
    wire        kept_put;               // a word the core keeps, and its place
    wire [KEEP_BITS-1:0] kept_at;
    wire [9:0]  report_end;             // the last word of the report's frame
    wire [31:0] report_now;             // the word of it that `word_index` asks for
    generate
        if (FRAMES != 0) begin : frames_to_top
            assign frame_put = rx_put;
            assign frame_put_at = rx_put_at;
            assign frame_put_word = rx_put_word;
            assign frame_done = rx_done;
            assign frame_good = rx_good;
            assign frame_user = rx_user;
            assign frame_words = rx_words;
            assign kept_put = rx_put && rx_put_at[PLACE_BITS-1:KEEP_BITS] == 0;
            assign kept_at = rx_put_at[KEEP_BITS-1:0];
            // the status after the report's checksum
            wire [5:0]  status_at = word_index[5:0] - report_last - 6'd1;
            assign report_end = {4'd0, report_last} + 10'd6;
            assign report_now = word_index[9:6] != 4'd0 ? 32'd0
                              : word_index[5:0] > report_last ? status[32 * status_at[2:0] +: 32]
                              : calibrated_met[1] ? report_calibrated[32 * word_index[5:0] +: 32]
                              : report_uncalibrated[32 * word_index[5:0] +: 32];
        end else begin : frames_here
            assign frame_put = 1'b0;
            assign frame_put_at = 7'd0;
            assign frame_put_word = 32'd0;
            assign frame_done = 1'b0;
            assign frame_good = 1'b0;
            assign frame_user = 26'd0;
            assign frame_words = 11'd0;
            assign kept_put = rx_put;
            assign kept_at = rx_put_at;
            assign report_end = {4'd0, report_last};
            assign report_now = word_index[9:6] != 4'd0 ? 32'd0
                              : calibrated_met[1] ? report_calibrated[32 * word_index[5:0] +: 32]
                              : report_uncalibrated[32 * word_index[5:0] +: 32];
        end
    endgenerate

    wire        link_clock;
    wire        link_request;
    wire        link_valid;
    wire        link_drive;
    wire [31:0] link_data;

    hspi_sender #(
        .HALF(HALF)
    ) sender (
        .clk(link_clk),
        .zero(zero),
        .yield(SETTINGS != 0 && mcu_request),
        .withdrawn(withdrawn),
        .start(start_any),
        .user(start_report ? 26'd3 : frames),
        .last(start_report ? report_end : 10'd255),
        .idle(idle),
        .index(word_index),
        .word(reporting ? report_word : word),
        .sent(sent),
        .link_clock(link_clock),
        .link_request(link_request),
        .link_valid(link_valid),
        .link_data(link_data),
        .link_drive(link_drive),
        .link_ready(mcu_ready)
    );

    reg [7:0] green_left = 8'd0;

    always @(posedge link_clk) begin
        credit_met <= credit_pin;
        credit_now <= credit_met;
        credit_before <= credit_now;
        if (settled != 2'd3) settled <= settled + 2'd1;
        // A credit while 255 frames are owed is lost; the MCU does not give that many. A
        // frame that gave way to the MCU's is owed again.
        if ((credit || withdrawn) && !start_any) begin
            if (owed != 8'hFF) owed <= owed + 8'd1;
        end else if (start_any && !credit && !withdrawn) begin
            owed <= owed - 8'd1;
        end

        filled_met <= filled;
        filled_seen <= filled_met;
        // The sender asks for word `index`, and takes it two clocks later at the earliest.
        // With HALF = 0 it asks a word ahead and takes it one clock later.
        word <= blocks[{empty_next, word_index[7:0]}];
        calibrated_met <= {calibrated_met[0], mem_ok};
        report_word <= report_now;
        if (start_report) reporting <= 1'b1;
        if (withdrawn) reporting <= 1'b0;
        if (sent && reporting) begin
            reporting <= 1'b0;
            report_owed <= 1'b0;
        end else if (sent) begin
            emptied[empty_next] <= !emptied[empty_next];
            empty_next <= !empty_next;
            frames <= frames + 26'd1;
        end

        restart_back_met <= restart_done;
        restart_back <= restart_back_met;
        zero <= 1'b0;
        put_late <= kept_put;
        put_at_late <= kept_at;
        put_word_late <= rx_put_word;
        if (put_late) got[put_at_late] <= put_word_late;
        start_came <= rx_done && rx_good && rx_user == 26'd1;
        stop_came <= rx_done && rx_good && rx_user == 26'd2;
        describe_came <= REPORT != 0 && rx_done && rx_good && rx_user == 26'd3;
        if (describe_came) report_owed <= 1'b1;
        start_words <= {WORDS != 0 && rx_words >= 11'd11, WORDS != 0 && rx_words >= 11'd12, WORDS != 0 && rx_words >= 11'd10,
                        WORDS != 0 && rx_words >= 11'd9,
                        rx_words >= 11'd6, rx_words >= 11'd2,
                        rx_words >= 11'd1};
        // The credit a describe's report takes does not begin sampling.
        // Nor does one in the very clock of a start or a stop: that frame decides.
        if (credit && armed && !start_came && !stop_came && !(REPORT != 0 && (report_owed || describe_came))) begin
            if (restarting) go_later <= 1'b1;
            else go <= !go;
            armed <= 1'b0;
        end
        if (go_later && !restarting && !start_came && !stop_came) begin
            go <= !go;
            go_later <= 1'b0;
        end
        if (start_again && restart_asked == restart_back) begin
            restart_asked <= !restart_asked;
            start_again <= 1'b0;
        end
        if (start_came) begin
            start_divide <= start_words[0] ? got[0][23:0] : 24'd0;
            start_channels <= start_words[0] ? got[0][25:24] : 2'd0;
            start_high <= start_words[0] && WORDS != 0 ? got[0][31:26] : 6'd0;
            start_setting <= start_words[1] ? got[1] : 32'd0;
            start_tenth <= start_words[4] ? got[KEEP_BITS == 4 ? 9 : 0] : 32'd0;
            start_eleventh <= start_words[6] ? got[KEEP_BITS == 4 ? 10 : 0] : 32'd0;
            start_wait <= start_words[5] && got[KEEP_BITS == 4 ? 11 : 0][0];
            start_mask <= start_words[2] ? got[2] : 32'd0;
            start_value <= start_words[2] ? got[3] : 32'd0;
            start_edge <= start_words[2] ? got[4] : 32'd0;
            start_pre <= start_words[2] ? got[5][15:0] : 16'd0;
            start_lanes <= start_words[3] ? {got[KEEP_BITS == 4 ? 8 : 0], got[KEEP_BITS == 4 ? 7 : 0], got[6]} : 96'd0;
            if (restarting) start_again <= 1'b1;
            else restart_asked <= !restart_asked;
            go_later <= 1'b0;
            owed <= 8'd0;
            frames <= 26'd0;
            empty_next <= 1'b0;
            zero <= 1'b1;
            armed <= 1'b1;
        end
        if (stop_came) begin
            stop_asked <= !stop_asked;
            armed <= 1'b0;
            go_later <= 1'b0;
        end

        // Green for 255 clocks of the link's: a blink, to the eye a glow while frames go.
        if (sent) green_left <= 8'hFF;
        else if (green_left != 8'd0) green_left <= green_left - 8'd1;
    end

    wire green = green_left != 8'd0;
    wire red = red_left != {TICK_BITS{1'b0}};

    wire [31:0] probe = {owed, fill_at, win_fired, win_drop, idle, !win_idle, out_ready, out_valid,
                         cmd_ready, in_ready, running, owed != 8'd0, empty_next, fill, full_here};
    assign to_mcu[3] = rx_ready;
    generate
        if (HALF == 0 && IO_REGISTERS != 0) begin : registered
            // An output register that takes DI[0] and DI[1] at a rising edge of its clock
            // and puts the first out for the half of the next period in which the clock is
            // high, the second for the half in which it is low; TI[0] is its tristate for
            // that period (seen on the suite's model, gateware/stream/PROVENANCE.md).
            GTP_OSERDES #(.OSERDES_MODE("ODDR"), .WL_EXTEND("FALSE"), .GRS_EN("TRUE"), .LRS_EN("TRUE"), .TSDDR_INIT(1'b0)) clock_out (
                .DO(to_mcu[0]), .TQ(), .DI(8'b0000_0010), .TI(4'd0),
                .RCLK(link_clk), .SERCLK(1'b0), .OCLK(1'b0), .RST(1'b0));
            GTP_OSERDES #(.OSERDES_MODE("ODDR"), .WL_EXTEND("FALSE"), .GRS_EN("TRUE"), .LRS_EN("TRUE"), .TSDDR_INIT(1'b0)) request_out (
                .DO(to_mcu[1]), .TQ(), .DI({6'd0, {2{link_request}}}), .TI(4'd0),
                .RCLK(link_clk), .SERCLK(1'b0), .OCLK(1'b0), .RST(1'b0));
            GTP_OSERDES #(.OSERDES_MODE("ODDR"), .WL_EXTEND("FALSE"), .GRS_EN("TRUE"), .LRS_EN("TRUE"), .TSDDR_INIT(1'b0)) valid_out (
                .DO(to_mcu[2]), .TQ(), .DI({6'd0, {2{link_valid}}}), .TI(4'd0),
                .RCLK(link_clk), .SERCLK(1'b0), .OCLK(1'b0), .RST(1'b0));
            // The probe, if asked for, while neither end sends; taken over on the link's clock.
            reg  [31:0] probe_here = 32'd0;
            always @(posedge link_clk) probe_here <= PROBE == 2 ? top_probe : probe;
            wire        probe_on = PROBE != 0 && !rx_busy;
            wire [31:0] line_data = PROBE != 0 && !link_drive ? probe_here : link_data;
            wire        line_drive = link_drive || probe_on;
            genvar d;
            for (d = 0; d < 32; d = d + 1) begin : data
                wire out, off;
                GTP_OSERDES #(.OSERDES_MODE("ODDR"), .WL_EXTEND("FALSE"), .GRS_EN("TRUE"), .LRS_EN("TRUE"), .TSDDR_INIT(1'b1)) ser (
                    .DO(out), .TQ(off), .DI({6'd0, {2{line_data[d]}}}), .TI({3'd0, !line_drive}),
                    .RCLK(link_clk), .SERCLK(1'b0), .OCLK(1'b0), .RST(1'b0));
                GTP_IOBUF #(.IOSTANDARD("DEFAULT")) pin (
                    .O(data_in[d]), .IO(mcu_data[d]), .I(out), .T(off));
            end
        end else begin : plain
            assign to_mcu[2:0] = {link_valid, link_request, HALF == 0 ? !link_clk : link_clock};
            // The probe only while the MCU does not send.
            assign mcu_data = link_drive ? link_data
                            : (PROBE != 0 && !rx_busy ? (PROBE == 2 ? top_probe : probe) : 32'bz);
            assign data_in = mcu_data;
        end
    endgenerate
    assign led_red_n   = !red;
    assign led_green_n = !green;
    assign led_blue_n  = !(counter[TICK_BITS] && !green && !red);

endmodule

`default_nettype wire
