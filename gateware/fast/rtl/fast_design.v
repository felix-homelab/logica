// SPDX-License-Identifier: Apache-2.0
//
// The fast capture design for the FNIRSI DLA-32 Plus (README.md): the 32 inputs sampled at
// 1 GS/s in the I/O (rtl/fast_inputs.v), LANES of them chosen by the start's lane map, one
// sample time in DIVIDE kept and packed into words on a 125 MHz word clock
// (rtl/fast_lanes.v), the words across to the stream core's 100 MHz through a FIFO that
// counts what does not fit (rtl/word_fifo.v), and plain blocks made of them
// (rtl/plain_blocks.v) that the stream core sends over the link to the MCU, a frame for every
// credit (gateware/stream/rtl/stream_core.v, WORDS = 1). No packer and no memory: the first
// mode, 8 lanes at 250 MS/s, is 250 MB/s raw, 256 MB/s in blocks, within the link's 480.
//
// fast_top.v and fast_pattern_top.v are this with PATTERN 0 and 1: with 1 the samples are the
// stream design's test pattern instead of the inputs, so that the host can check every sample.
//
// The start (stream_core.v) begins a capture: sampling from the next credit, the block number
// and the index at 0. Its word 1 sets the input threshold as in gateware/inputs (bits 10:0
// the duty of 2,048, bit 11 the sign; until a start DUTY and SIGN); the other bits of it are
// not read, so the PWM outputs, which this design holds low, cannot be switched on. Words 6
// to 8, if sent, are the lane map; without them lane i is input i. Its word 0 (rate and
// channels) and words 2 to 5 (a trigger) are not read: the build fixes the rate and the lanes.
// A stop ends the capture with an empty last block.
//
// With MEMORY = 1 every block goes through the board's DDR3 on its way to the link, and past it
// while it is empty (gateware/memory/README.md, "The way past the memory"): the core's stage,
// the memory's FIFO and its way out (stream_core.v, MEMORY = 1 with WORDS = 1). The top holds the
// memory (gateware/memory/rtl/memory_buffer.v) and hands its logic clock in as `clk_mem`, on
// which the core, the blocks and the reading side of the word FIFO then run, and the memory's
// FIFO on the `mem_` ports. 512 MB at 256 MB/s are two seconds of a link that carries nothing:
// the slow start of the USB stream and its short dips no longer drop anything. Until the memory
// has calibrated its reads, and if it never does, every block goes past it as without it.
// Between frames the data lines then show a word for `dla_fw hspi lines` (stream_core.v,
// PROBE = 2), taken over when the link was last idle while its clock ran:
//
//   31  the memory is calibrated     30  samples were dropped since the start
//   29:26  1010, the word's mark     25:0  the most words of 16 bytes the memory held since
//                                          the start (its high-water mark)
//
// With MODES = 1 (the builds with the memory) the design also answers a describe frame with its
// report (stream_core.v, REPORT = 1; rtl/fast_report.v), and the start's word 0 chooses the mode
// (rtl/fast_modes.v): 4, 8, 16 or 32 lanes at any rate of 1 GS/s divided by a whole number, up
// to 250 MB/s of samples without a drop (4 at 500 MS/s, 8 at 250, 16 at 125, 32 at 62.5) and
// beyond that with whole blocks dropped and said; or 1 or 2 channels at 1 GS/s, folded into
// blocks of 4 lanes. The blocks' width follows; LANES and DIVIDE are then not used.
//
// With PACKED = 1 (with MODES = 1) the words are packed on the word clock, a word a clock
// (gateware/packer/rtl/word_packer.v), into blocks of runs wherever the signal stands still long
// enough, plain blocks elsewhere, and the blocks cross whole to the core (rtl/block_fifo.v,
// rtl/block_pass.v) instead of the words (README.md, "Packed"). Every mode and rate is packed.
// A word that finds no room for a new block is dropped, said in the next block. With PATTERN = 1
// the start's word 9 chooses the test pattern: 0 the stream pattern, else one that changes every
// that many samples (bits 23:0; rtl/fast_divide.v).
//
// With RELEASE = 1 (with MODES = 1 and PACKED = 1; rtl/fast_release_top.v) the report is the first
// release's (rtl/fast_release_report.v): the stock analyser's stream rates and no more. Nothing
// else differs: a start that asks for a faster rate still gets it.
//
// With CHANGES = 1 (with RELEASE = 1 too; rtl/fast_changes_top.v) the packer makes blocks of changes
// in place of blocks of runs (gateware/packer/rtl/changes_packer.v; issue #250) and the report says
// so (rtl/fast_changes_report.v): README.md, "Blocks of changes". With 0 the design is what it was
// without the parameter.
//
// With PLAIN_FROM under 1,920 too (rtl/fast_needed_top.v) the packer chooses by how full the memory is
// (README.md, "Changes when needed"): while the link keeps up, a block whose changes take PLAIN_FROM
// groups of 4 bits or more goes plain, which the computer reads with less work; once the memory holds
// 2^PRESSED_LOG words of 16 bytes, only what changes would hardly make smaller does, until it holds
// fewer than 2^EASED_LOG again. Without the memory, and until it is calibrated, the link never counts
// as keeping up. For the bench a start's word 1 can name other levels for its capture: bits 17:14
// PLAIN_FROM / 128 (15: always changes), 22:18 PRESSED_LOG, 27:23 EASED_LOG, each 0 for what the
// design was built with.
//
// With WIDE = 1 (with CHANGES = 1 and MEMORY = 1; the release's builds) the packer has four slots and
// its blocks leave it 128 bits a clock on the core's clock, straight into the core's stage before the
// memory (gateware/packer/rtl/wide_packer.v; README.md, "The wide path"; issue #525): no FIFO of 32
// bits, which passes 400 MB/s, is on the way. The blocks are the same bit for bit. WIDE
// and what is for it are there only where the macro WIDE_PATH is defined (../wide_path.tcl), so that
// the builds without it keep their bitstreams.
//
// The builds with the modes also say in status words after the report which settings are in force
// (rtl/fast_settings.v): the start's nonce, and how many frames were refused. TAKES says which
// of the frames for a trigger table, the outputs and the light a build takes; the others are
// refused.
//
// With TAKES[1] = 1 (the release's builds) an outputs frame sets the four signal outputs
// (rtl/fast_outputs.v; README.md, "The outputs"). They are off after load, and nothing but such a
// frame switches one on or off: a capture's start and stop do not reach them.
//
// With TAKES[2] = 1 (the release's builds) the light is rtl/fast_light.v's (README.md, "The
// light"): the state the MCU's last light frame said, and over it that the design captures, waits
// for the trigger or dropped samples. Otherwise it is the core's.
//
// With TAKES[0] = 1 (the release's builds) a start whose word 11 has bit 0 set waits for the
// trigger (rtl/fast_trigger.v, rtl/trigger_gate.v; README.md, "The trigger in the design"): its
// first block is the 250 words before the trigger's sample, its second begins with that one.
//
// How the two sides of the FIFO meet: the core's `run` crosses to the word clock through two
// registers and is the lanes' `active`; that crosses back the same way. The core counts the
// words of the capture as done (`blk_idle`) once the two agree, have for 8 clocks, `run` is
// low and the FIFO is empty: no word of the capture is then still on its way. The lane map
// crosses while `active` is low, and holds from long before it rises until after it falls.

`default_nettype none

module fast_design #(
    parameter LANES = 8,
    parameter DIVIDE = 4,       // base clocks of 1 ns a sample: 250 MS/s
    parameter PATTERN = 0,
    parameter DUTY = 384,       // the threshold until a start: right for 3.3 V logic
    parameter SIGN = 0,
    parameter FIFO_BITS = 11,   // the FIFO: 2^FIFO_BITS words
    parameter SIM = 0,          // 1: for the simulator, which has no model of the link's I/O registers
    parameter TICK_BITS = 25,
    parameter MEMORY = 0,       // 1: the blocks through the DDR3 the top holds (above)
    parameter MODES = 0,        // 1: the mode from the start (rtl/fast_modes.v); LANES and DIVIDE unused
    parameter PACKED = 0,       // 1, with MODES = 1: the packer at a word a clock (above)
    parameter FLUSH_BITS = 17,  // with PACKED = 1: a block goes out 2^FLUSH_BITS word clocks (1 ms) after it began
    parameter RELEASE = 0,      // 1: the report offers the first release's rates (above)
    parameter CHANGES = 0,      // 1: blocks of changes (above)
`ifdef WIDE_PATH
    parameter WIDE = 0,         // 1: the blocks 128 bits a clock to the memory (above)
`endif
    parameter PLAIN_FROM = 1920,            // with CHANGES = 1: under 1,920, changes when needed (above);
                                            // a multiple of 128
    parameter PRESSED_LOG = 21,             // 2^21 words of 16 bytes: 32 MiB
    parameter EASED_LOG = 18,               // 4 MiB
    parameter [2:0] TAKES = 3'd0    // the settings frames taken: bit 0 trigger tables, 1 outputs, 2 light
) (
    input  wire        clk_50m,
    input  wire [4:0]  from_mcu,
    output wire [3:0]  to_mcu,
    inout  wire [31:0] mcu_data,
    output wire        led_red_n,
    output wire        led_green_n,
    output wire        led_blue_n,
    output wire [3:0]  pwm_out,
    output wire        threshold_level,
    output wire        threshold_sign,
    input  wire [31:0] input_a,
    // With MEMORY = 1: the memory's logic clock and its FIFO (gateware/memory/rtl/
    // memory_buffer.v), on that clock; else unused, and may be left unconnected.
    input  wire         clk_mem,
    input  wire         clk_mem_ready,
    output wire         mem_wr_valid,
    output wire [127:0] mem_wr_data,
    input  wire         mem_wr_ready,
    input  wire         mem_rd_valid,
    input  wire [127:0] mem_rd_data,
    output wire         mem_rd_ready,
    input  wire         mem_empty,
    input  wire         mem_ok
);

    // ---- clocks ----
    wire clk_io_r1, clk_io_r2, clk_word, io_rst, word_ready;
    fast_clocks io_clocks (
        .clk_50m(clk_50m), .clk_io_r1(clk_io_r1), .clk_io_r2(clk_io_r2), .clk_word(clk_word),
        .io_rst(io_rst), .word_ready(word_ready));
    // the core's: 100 MHz from a PLL of its own, or with the memory the memory's logic clock
    wire clk_pll, clk_pll_ready;
    sample_clock #(.PLL(1)) clocks (.clk_50m(clk_50m), .clk(clk_pll), .ready(clk_pll_ready));
    wire clk = MEMORY != 0 ? clk_mem : clk_pll;
    wire clk_ready = MEMORY != 0 ? clk_mem_ready : clk_pll_ready;

    // ---- the inputs and the words, on the word clock ----
    wire [255:0] times;
    fast_inputs inputs (
        .clk_io_r1(clk_io_r1), .clk_io_r2(clk_io_r2), .clk_word(clk_word), .io_rst(io_rst),
        .pins(input_a), .times(times));

    wire        run;
    wire [95:0] lane_words;
    wire        lanes_given;
    // lane i of the start's map: word i / 6, bits 5 (i % 6) up; without a map, input i
    reg  [79:0] map_here;
    integer     lane;
    always @* begin
        for (lane = 0; lane < 16; lane = lane + 1)
            map_here[5*lane +: 5] = lanes_given ? lane_words[32*(lane / 6) + 5*(lane % 6) +: 5]
                                                : lane;
    end

    reg  [1:0]  run_met = 2'b00;            // run_met[1]: `active`
    reg  [79:0] map_word = 80'd0;
    wire        active = run_met[1] && word_ready;
    always @(posedge clk_word) begin
        run_met <= {run_met[0], run};
        if (!active) map_word <= map_here;
    end

    // With MODES = 1 the start's word 0 says the mode (rtl/fast_modes.v): bits 25:24 the width
    // (0: 32 lanes, 1: 16, 2: 8, 3: 4), bits 27:26 the sample times a 4-lane sample holds (1:
    // two, 2: four; those fold at 1 GS/s), bits 23:0 the nanoseconds a sample takes (the divide):
    // 0 for the width's top rate (8 lanes 4, 16 lanes 8, 32 lanes 16, 4 lanes 2), and under the
    // least a width takes (8: 2, 16: 4, 32: 8, 4: 1) that least. Until a start, 8 lanes at
    // 250 MS/s. Mode and divide cross to the word clock while `active` is low, as the map.
    wire [31:0] start_word;
    wire [31:0] start_more;
    wire [31:0] start_lanes_used;       // word 10: a bit a lane in use, 0 for all
    wire        setting_given;
    wire [31:0] setting;                // word 1: the threshold, and the levels above
    wire [1:0]  asked_width = start_word[25:24];
    wire [1:0]  asked_times = start_word[27:26];
    wire [23:0] asked_ns = start_word[23:0];
    wire [2:0]  mode_asked = !setting_given ? 3'd0
                           : asked_width == 2'd2 ? 3'd0
                           : asked_width == 2'd1 ? 3'd1
                           : asked_width == 2'd0 ? 3'd2
                           : asked_times == 2'd1 ? 3'd4
                           : asked_times == 2'd2 ? 3'd5 : 3'd3;
    wire [23:0] top_ns = mode_asked == 3'd0 ? 24'd4 : mode_asked == 3'd1 ? 24'd8
                       : mode_asked == 3'd2 ? 24'd16 : 24'd2;
    wire [23:0] least_ns = mode_asked == 3'd0 ? 24'd2 : mode_asked == 3'd1 ? 24'd4
                         : mode_asked == 3'd2 ? 24'd8 : 24'd1;
    wire [23:0] divide_asked = !setting_given || asked_ns == 24'd0 ? top_ns
                             : asked_ns < least_ns ? least_ns : asked_ns;
    // the blocks' width code: 0 for 8 lanes, 1 for 16, 2 for 32, 3 for 4
    reg  [1:0]  width_code = 2'd0;
    reg  [2:0]  mode_word = 3'd0;
    reg  [23:0] divide_word = 24'd4;
    reg  [23:0] period_word = 24'd0;    // with PATTERN = 1: the test pattern's period, 0 the stream pattern's
    reg  [31:0] used_word = 32'hFFFF_FFFF;
    always @(posedge clk_word) begin
        if (!active) begin
            used_word <= start_lanes_used == 32'd0 ? 32'hFFFF_FFFF : start_lanes_used;
            mode_word <= mode_asked;
            divide_word <= divide_asked;
            period_word <= PATTERN != 0 && setting_given ? start_more[23:0] : 24'd0;
        end
    end

    wire        word_valid;
    wire [31:0] word;
    wire [3:0]   kept;                  // the samples kept, of all 32 inputs, for the trigger
    wire [255:0] kept_samples;
    generate
        if (MODES != 0) begin : modes
            fast_modes #(.PATTERN(PATTERN)) lanes (
                .clk(clk_word), .active(active), .mode(mode_word), .divide(divide_word),
                .period(period_word), .times(times), .map(map_word), .used(used_word),
                .kept(kept), .kept_samples(kept_samples), .word_valid(word_valid), .word(word));
        end else begin : fixed
            fast_lanes #(.LANES(LANES), .DIVIDE(DIVIDE), .PATTERN(PATTERN)) lanes (
                .clk(clk_word), .active(active), .times(times), .map(map_word),
                .word_valid(word_valid), .word(word));
            assign kept = 4'd0;
            assign kept_samples = 256'd0;
        end
    endgenerate

    // ---- the trigger, and the gate that holds the words back until it fires ----
    // With TAKES[0] = 1 (with PACKED = 1) a start whose word 11 has bit 0 set waits for the table
    // in force; that crosses while `active` is low, as the mode. A start that waits without a table
    // waits until the stop.
    wire         start_waits;
    wire [6:0]   table_at;
    wire [31:0]  table_word;
    wire         table_given;
    wire [1:0]   trigger_state;         // to the settings' status (rtl/fast_settings.v)
    wire [4:0]   trigger_level;
    wire         gate_active, gate_valid, gate_cut;     // the words, to the packer
    wire [31:0]  gate_word;
    wire         restart;
    generate
        if (TAKES[0]) begin : triggered
            reg          gated = 1'b0;
            reg          table_here = 1'b0;
            reg  [2:0]   sample_bits = 3'd3;    // log2 of the bits a kept sample has in a word
            reg  [12:0]  from = 13'd1000;       // 250 words of samples
            reg  [1:0]   restart_met = 2'b00;
            wire         fired;
            wire [15:0]  fired_at;
            wire [4:0]   level;
            reg  [1:0]   state = 2'd0;          // as the status has it, until the next start
            reg  [4:0]   level_gray = 5'd0;
            always @(posedge clk_word) begin
                if (!active) begin
                    gated <= start_waits;
                    table_here <= table_given;
                    case (mode_word)
                        3'd0: begin sample_bits <= 3'd3; from <= 13'd1000; end
                        3'd1: begin sample_bits <= 3'd4; from <= 13'd500; end
                        3'd2: begin sample_bits <= 3'd5; from <= 13'd250; end
                        3'd3: begin sample_bits <= 3'd2; from <= 13'd2000; end
                        3'd4: begin sample_bits <= 3'd1; from <= 13'd4000; end
                        default: begin sample_bits <= 3'd0; from <= 13'd8000; end
                    endcase
                end
                restart_met <= {restart_met[0], restart};
                if (active && gated) begin
                    state <= fired ? 2'd2 : 2'd1;
                    level_gray <= level ^ (level >> 1);
                end else if (active || restart_met[1]) begin
                    state <= 2'd0;
                    level_gray <= 5'd0;
                end
            end
            fast_trigger trigger (
                .clk(clk_word), .active(active && gated && table_here), .from(from), .count(kept),
                .samples(kept_samples), .table_at(table_at), .table_word(table_word),
                .fired(fired), .fired_at(fired_at), .level(level));
            trigger_gate gate (
                .clk(clk_word), .active(active), .gated(gated), .sample_bits(sample_bits),
                .word_valid(word_valid), .word(word), .fired(fired), .fired_at(fired_at),
                .out_active(gate_active), .out_valid(gate_valid), .out_word(gate_word),
                .out_cut(gate_cut));
            assign trigger_state = state;
            assign trigger_level = level_gray;
        end else begin : no_trigger
            assign table_at = 7'd0;
            assign trigger_state = 2'd0;
            assign trigger_level = 5'd0;
            assign gate_active = active;
            assign gate_valid = word_valid;
            assign gate_word = word;
            assign gate_cut = 1'b0;
        end
    endgenerate

    // ---- across to the core's clock: the words (plain) or whole packed blocks ----
    wire        fifo_valid;
    wire [32:0] fifo_data;
    wire        fifo_take;
    wire        fifo_empty;
    wire        words_done;             // with PACKED = 1: the packer has nothing of the capture left
    reg  [1:0]  done_met = 2'b00;
    reg  [1:0]  active_met = 2'b00;     // active_met[1]: the word side's `active`, seen here
    reg  [3:0]  agreed = 4'd0;          // clocks the two have agreed
    always @(posedge clk) begin
        active_met <= {active_met[0], active};
        done_met <= {done_met[0], words_done};
        if (active_met[1] != run) agreed <= 4'd0;
        else if (agreed != 4'd8) agreed <= agreed + 4'd1;
    end
    wire words_idle = !run && !active_met[1] && agreed == 4'd8 && fifo_empty
                      && (PACKED == 0 || done_met[1]);

    wire        ending;
    wire        blk_valid, blk_end, blk_ready, blk_lost;
    wire [31:0] blk_word;
`ifdef WIDE_PATH
    wire        row_valid, row_ready;   // with WIDE = 1: the blocks' rows
    wire [127:0] row_data;
`endif
    always @(posedge clk)
        width_code <= mode_asked == 3'd0 ? 2'd0 : mode_asked == 3'd1 ? 2'd1
                    : mode_asked == 3'd2 ? 2'd2 : 2'd3;
    // whether the link keeps up (below), on the word clock: it may come a clock sooner or later
    reg         pressed = 1'b1;
    reg  [1:0]  easy_met = 2'b00;
    always @(posedge clk_word) easy_met <= {easy_met[0], !pressed};
    // the level from which a block goes plain meanwhile; crosses as the mode
    localparam [3:0] PLAIN_AS_BUILT = PLAIN_FROM / 128;
    reg  [3:0]  easy_from = PLAIN_AS_BUILT;
    always @(posedge clk_word) if (!active)
        easy_from <= setting_given && setting[17:14] != 4'd0 ? setting[17:14] : PLAIN_AS_BUILT;
    // the blocks' width code on the word clock, for the packer: crosses as the mode
    wire [1:0]  word_width = mode_word == 3'd0 ? 2'd0 : mode_word == 3'd1 ? 2'd1
                           : mode_word == 3'd2 ? 2'd2 : 2'd3;
    generate
        if (PACKED != 0 && CHANGES == 0) begin : packing
            wire        packed_valid;
            wire [31:0] packed_word;
            wire        packed_room;
            word_packer #(.FLUSH_BITS(FLUSH_BITS)) packer (
                .clk(clk_word), .active(gate_active), .width(word_width), .in_valid(gate_valid),
                .in_word(gate_word), .in_cut(gate_cut),
                .out_valid(packed_valid), .out_word(packed_word),
                .out_room(packed_room), .done(words_done), .lost());
            wire [31:0] block_data;
            block_fifo #(.AW(FIFO_BITS)) fifo (
                .clk_w(clk_word), .w_valid(packed_valid), .w_data(packed_word), .w_room(packed_room),
                .overrun(),
                .clk_r(clk), .r_valid(fifo_valid), .r_data(block_data), .r_take(fifo_take),
                .r_empty(fifo_empty));
            assign fifo_data = {1'b0, block_data};
            block_pass blocks (
                .clk(clk), .rst(restart), .in_valid(fifo_valid), .in_data(block_data),
                .in_take(fifo_take), .lost(blk_lost),
                .out_valid(blk_valid), .out_word(blk_word), .out_end(blk_end), .out_ready(blk_ready));
`ifdef WIDE_PATH
        end else if (PACKED != 0 && WIDE != 0) begin : packing_wide
            wire [1:0]  fold = mode_word == 3'd4 ? 2'd1 : mode_word == 3'd5 ? 2'd2 : 2'd0;
            wide_packer #(.FLUSH_BITS(FLUSH_BITS)) packer (
                .clk(clk_word), .active(gate_active), .width(word_width), .fold(fold),
                .in_valid(gate_valid), .in_word(gate_word), .in_cut(gate_cut), .in_easy(easy_met[1]),
                .easy_from(easy_from), .done(words_done), .lost(),
                .clk_out(clk), .restart(restart), .out_valid(row_valid), .out_data(row_data),
                .out_ready(row_ready), .out_idle(fifo_empty));
            assign fifo_valid = 1'b0;
            assign fifo_data = 33'd0;
            assign {blk_valid, blk_end, blk_word} = 34'd0;
            // as block_pass.v: a block's first row says that samples were dropped before it
            reg  [5:0]  row_at = 6'd0;
            reg         row_lost = 1'b0;
            assign blk_lost = row_lost;
            always @(posedge clk) begin
                row_lost <= row_valid && row_ready && row_at == 6'd0 && row_data[4];
                if (restart) row_at <= 6'd0;
                else if (row_valid && row_ready) row_at <= row_at + 6'd1;
            end
`endif
        end else if (PACKED != 0) begin : packing_changes
            // as above, with the other packer; beside the width it is told how the samples fold
            wire        packed_valid;
            wire [31:0] packed_word;
            wire        packed_room;
            wire [1:0]  fold = mode_word == 3'd4 ? 2'd1 : mode_word == 3'd5 ? 2'd2 : 2'd0;
            changes_packer #(.FLUSH_BITS(FLUSH_BITS)) packer (
                .clk(clk_word), .active(gate_active), .width(word_width), .fold(fold),
                .in_valid(gate_valid), .in_word(gate_word), .in_cut(gate_cut), .in_easy(easy_met[1]),
                .easy_from(easy_from),
                .out_valid(packed_valid), .out_word(packed_word),
                .out_room(packed_room), .done(words_done), .lost());
            wire [31:0] block_data;
            block_fifo #(.AW(FIFO_BITS)) fifo (
                .clk_w(clk_word), .w_valid(packed_valid), .w_data(packed_word), .w_room(packed_room),
                .overrun(),
                .clk_r(clk), .r_valid(fifo_valid), .r_data(block_data), .r_take(fifo_take),
                .r_empty(fifo_empty));
            assign fifo_data = {1'b0, block_data};
            block_pass blocks (
                .clk(clk), .rst(restart), .in_valid(fifo_valid), .in_data(block_data),
                .in_take(fifo_take), .lost(blk_lost),
                .out_valid(blk_valid), .out_word(blk_word), .out_end(blk_end), .out_ready(blk_ready));
        end else begin : plain
            wire [31:0] words_lost;
            assign words_done = 1'b1;
            word_fifo #(.AW(FIFO_BITS), .BLOCK(250)) fifo (
                .clk_w(clk_word), .w_active(active), .w_valid(word_valid), .w_data(word),
                .lost(words_lost), .overrun(),
                .clk_r(clk), .r_valid(fifo_valid), .r_data(fifo_data), .r_take(fifo_take),
                .r_empty(fifo_empty));
            plain_blocks #(.LANES(LANES), .MODES(MODES)) blocks (
                .clk(clk), .rst(restart), .finish(ending), .width(width_code),
                .in_valid(fifo_valid), .in_data(fifo_data), .in_take(fifo_take), .lost(blk_lost),
                .out_valid(blk_valid), .out_word(blk_word), .out_end(blk_end), .out_ready(blk_ready));
        end
    endgenerate
`ifdef WIDE_PATH
    generate if (PACKED == 0 || CHANGES == 0 || WIDE == 0) begin : no_rows
        assign row_valid = 1'b0;
        assign row_data = 128'd0;
    end endgenerate
`endif

    wire        core_wr_valid, core_rd_ready;
    wire [31:0] probe;
    // The report a describe frame gets (rtl/fast_report.v, from the protocol crate's
    // design::fast), or the release's: only the builds with the modes say what they are.
    wire [32*64-1:0] report_uncalibrated;
    wire [32*64-1:0] report_calibrated;
    wire [5:0]       report_last;
    generate
        if (RELEASE != 0 && CHANGES == 0) begin : release_report
            fast_release_report #(.PATTERN(PATTERN)) report (
                .uncalibrated(report_uncalibrated),
                .calibrated(report_calibrated),
                .last(report_last));
        end else if (CHANGES != 0 && PLAIN_FROM < 1920) begin : needed_report
            fast_needed_report #(.PATTERN(PATTERN)) report (
                .uncalibrated(report_uncalibrated),
                .calibrated(report_calibrated),
                .last(report_last));
        end else if (CHANGES != 0) begin : changes_report
            fast_changes_report #(.PATTERN(PATTERN)) report (
                .uncalibrated(report_uncalibrated),
                .calibrated(report_calibrated),
                .last(report_last));
        end else begin : bench_report
            fast_report #(.PATTERN(PATTERN)) report (
                .uncalibrated(report_uncalibrated),
                .calibrated(report_calibrated),
                .last(report_last));
        end
    endgenerate

    // ---- the settings frames and the status words, on the link's clock ----
    wire         frame_clk, frame_put, frame_done, frame_good;
    wire [6:0]   frame_put_at;
    wire [31:0]  frame_put_word;
    wire [25:0]  frame_user;
    wire [10:0]  frame_words;
    wire [32*6-1:0] status;
    wire         outputs_new, outputs_align;            // to the outputs, below
    wire [3:0]   outputs_on;
    wire [111:0] outputs_period, outputs_high;
    wire [1:0]   light_state;                           // to the light, below
    wire         light_given;
    generate
        if (MODES != 0) begin : settings
            fast_settings #(.TRIGGER(TAKES[0]), .OUTPUTS(TAKES[1]), .LIGHT(TAKES[2])) taken (
                .clk(frame_clk), .put(frame_put), .put_at(frame_put_at), .put_word(frame_put_word),
                .done(frame_done), .good(frame_good), .user(frame_user), .words(frame_words),
                .status(status),
                .table_clk(clk_word), .table_at(table_at), .table_word(table_word), .table_bank(),
                .table_given(table_given), .table_held(run), .trigger_state(trigger_state),
                .trigger_level(trigger_level),
                .outputs_new(outputs_new), .outputs_align(outputs_align), .outputs_on(outputs_on),
                .outputs_period(outputs_period), .outputs_high(outputs_high),
                .light(light_state), .light_given(light_given));
        end else begin : no_settings
            assign status = {32*6{1'b0}};
            assign table_word = 32'd0;
            assign table_given = 1'b0;
            assign {outputs_new, outputs_align, outputs_on} = 6'd0;
            assign {outputs_period, outputs_high} = 224'd0;
            assign {light_state, light_given} = 3'd0;
        end
    endgenerate

    wire [2:0]   core_dark;             // the core's own light: red, green, blue, on when low
    stream_core #(
        .MCU_CLOCK(1),
        .HALF(0),                   // the link at 120 MHz, a word in every clock: 480 MB/s
        .IO_REGISTERS(SIM == 0),
        .TICK_BITS(TICK_BITS),
        .SETTINGS(1),
        .MEMORY(MEMORY),
        .BYPASS(1),
        .PROBE(MEMORY != 0 ? 2 : 0),
        .WORDS(1),
`ifdef WIDE_PATH
        .WIDE(WIDE),
`endif
        .REPORT(MODES),
        .FRAMES(MODES)
    ) core (
        .clk_50m(clk_50m),
        .clk_sample(clk),
        .clk_sample_ready(clk_ready),
        .from_mcu(from_mcu),
        .to_mcu(to_mcu),
        .mcu_data(mcu_data),
        .led_red_n(core_dark[2]),
        .led_green_n(core_dark[1]),
        .led_blue_n(core_dark[0]),
        .sample(32'd0),
        .tick(),
        .index(),
        .setting(setting),
        .setting_given(setting_given),
        .mem_wr_valid(core_wr_valid),
        .mem_wr_data(mem_wr_data),
        .mem_wr_ready(MEMORY != 0 && mem_wr_ready),
        .mem_rd_valid(MEMORY != 0 && mem_rd_valid),
        .mem_rd_data(mem_rd_data),
        .mem_rd_ready(core_rd_ready),
        .mem_empty(MEMORY == 0 || mem_empty),
        .mem_ok(MEMORY != 0 && mem_ok),
        .run(run),
        .restart(restart),
        .ending(ending),
        .lane_words(lane_words),
        .lanes_given(lanes_given),
        .start_word(start_word),
        .start_more(start_more),
        .start_lanes_used(start_lanes_used),
        .start_waits(start_waits),
        .blk_valid(blk_valid),
        .blk_word(blk_word),
        .blk_end(blk_end),
        .blk_ready(blk_ready),
        .blk_idle(words_idle),
        .blk_lost(blk_lost),
`ifdef WIDE_PATH
        .row_valid(row_valid),
        .row_data(row_data),
        .row_ready(row_ready),
`endif
        .top_probe(probe),
        .report_uncalibrated(report_uncalibrated),
        .report_calibrated(report_calibrated),
        .report_last(report_last),
        .frame_clk(frame_clk),
        .frame_put(frame_put),
        .frame_put_at(frame_put_at),
        .frame_put_word(frame_put_word),
        .frame_done(frame_done),
        .frame_good(frame_good),
        .frame_user(frame_user),
        .frame_words(frame_words),
        .status(status)
    );
    assign mem_wr_valid = core_wr_valid;
    assign mem_rd_ready = core_rd_ready;

    // ---- with the memory: its high-water mark since the start, for the probe ----
    reg  [25:0] held = 26'd0;           // words of the memory's FIFO written and not yet read
    reg  [25:0] most_held = 26'd0;
    reg         dropped_since = 1'b0;
    wire        held_in = core_wr_valid && mem_wr_ready;
    wire        held_out = mem_rd_valid && core_rd_ready;
    always @(posedge clk) begin
        if (held_in && !held_out) held <= held + 26'd1;
        else if (held_out && !held_in) held <= held - 26'd1;
        if (held > most_held) most_held <= held;
        if (blk_lost) dropped_since <= 1'b1;
        if (restart) begin
            most_held <= 26'd0;
            dropped_since <= 1'b0;
        end
    end
    assign probe = {MEMORY != 0 && mem_ok, dropped_since, 4'b1010, most_held};

    // ---- with changes when needed: whether the link keeps up, by what the memory holds ----
    // The levels are powers of two, so that comparing takes little logic with a start's levels too.
    wire [4:0]  pressed_log = setting_given && setting[22:18] != 5'd0 ? setting[22:18] : PRESSED_LOG[4:0];
    wire [4:0]  eased_log = setting_given && setting[27:23] != 5'd0 ? setting[27:23] : EASED_LOG[4:0];
    reg  [25:0] pressed_bits = 26'h3FFFFFF << PRESSED_LOG;  // the bits of `held` that say it is reached
    reg  [25:0] eased_bits = 26'h3FFFFFF << EASED_LOG;
    reg         held_much = 1'b0, held_little = 1'b0;
    always @(posedge clk) begin
        pressed_bits <= 26'h3FFFFFF << pressed_log;
        eased_bits <= 26'h3FFFFFF << eased_log;
        held_much <= |(held & pressed_bits);
        held_little <= ~|(held & eased_bits);
        if (PLAIN_FROM >= 1920 || MEMORY == 0 || !mem_ok || held_much) pressed <= 1'b1;
        else if (held_little) pressed <= 1'b0;
    end

    // ---- the threshold: an 11-bit PWM and its sign, as gateware/inputs sets them ----
    reg  [10:0] pwm_count = 11'd0;
    wire [10:0] duty = setting_given ? setting[10:0] : DUTY[10:0];
    always @(posedge clk) pwm_count <= pwm_count + 11'd1;
    assign threshold_level = pwm_count < duty;
    assign threshold_sign = setting_given ? setting[11] : (SIGN != 0);

    // ---- the light ----
    // The trigger's state holds after a capture that was stopped while it waited, for the status;
    // the light says waiting only while the capture runs.
    generate
        if (TAKES[2]) begin : states
            fast_light #(.TICK_BITS(TICK_BITS), .DIM_BITS(TICK_BITS < 12 ? TICK_BITS : 12)) light (
                .clk(clk), .state(light_state), .given(light_given),
                .waiting(run && trigger_state[0]), .capturing(run), .lost(blk_lost),
                .led_red_n(led_red_n), .led_green_n(led_green_n), .led_blue_n(led_blue_n));
        end else begin : no_states
            assign {led_red_n, led_green_n, led_blue_n} = core_dark;
        end
    endgenerate

    // ---- the four signal outputs, on the core's clock (its 100 MHz make their 5 ns unit) ----
    generate
        if (TAKES[1]) begin : signals
            fast_outputs #(.IO_REGISTERS(SIM == 0)) outputs (
                .clk(clk), .ready(clk_ready), .change(outputs_new), .align(outputs_align),
                .on(outputs_on), .period(outputs_period), .high(outputs_high), .pwm_out(pwm_out));
        end else begin : no_signals
            assign pwm_out = 4'b0000;
        end
    endgenerate

endmodule

`default_nettype wire
