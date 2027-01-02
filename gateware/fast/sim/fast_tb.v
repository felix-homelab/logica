// SPDX-License-Identifier: Apache-2.0
//
// Runs the fast design (rtl/fast_design.v) in a simulator with the suite's primitives stood in
// for (sim/fast_models.v), its real clocks (500 MHz I/O, 125 MHz words, 100 MHz core) and the
// MCU's block modelled as in gateware/stream/sim/stream_tb.v: it answers a request with ready,
// takes a word at every rising edge of the link's 120 MHz clock while valid is high, and sends
// settings as frames of its own. Every frame is checked as the block checks it (header, 256
// payload words, CRC-32), and every block as the layout says (devices/fnirsi-dla/docs/
// packed-stream.md): the mark and version, plain 8 channels, the number one more each time,
// the first sample's index where the last block ended (or further on, with flag bit 4, by the
// samples the design dropped), the count of words and samples, unused words 0, the CRC-32.
// The payload words go to a file, one word in a line, for check.sh to hand to the reference
// decoder (`stream_check`), which checks every sample of the pattern.
//
// PATTERN = 1 (the test pattern), three parts:
//  1. credits well ahead of the blocks: 60 blocks, and the FIFO must never drop a word at the
//     full rate of 250 MB/s; the time the blocks took must be 250 MS/s;
//  2. no credits for a while, then one every 20 us: the core's buffers fill, then the FIFO,
//     and the FIFO must drop, count and say so;
//  3. credits ahead again, then a stop: the blocks go on where they were, and the capture ends
//     with its last block, empty.
// It prints the words the FIFO dropped; check.sh compares them with the samples the decoder
// says the design dropped (4 to a word).
//
// PATTERN = 0 (the inputs): every input is driven with a walking one in steps of 4 ns, input k
// high in the step m with m mod 32 = k, and a start with a lane map chooses inputs 5, 31, 0,
// 17, 9, 2, 24 and 12 (both banks) for lanes 0 to 7. Then lane i must be high exactly in the
// samples n with (n + p) mod 32 = map[i], for one p over the whole capture: each lane reads
// its own input, at 250 MS/s, in order, and no sample is missing.
//
// A drop never cuts a block short: the FIFO drops whole blocks (rtl/word_fifo.v), so every
// block but the one a stop ends holds 250 words, and what a block says was dropped before it is
// whole blocks, 1,000 samples each.
//
// MEMORY = 1: the design with the memory (sim/memory_stand_in.v, the real controller on our
// model of the memory, 32 blocks of it). The start waits until the memory is there. In part 2
// the 60 us without credits must drop nothing (the memory takes the blocks up), the credits one
// every 20 us must fill it and then drop whole blocks; the memory's high-water mark is printed,
// and after the stop the data lines between frames must show it (stream_core.v, PROBE = 2),
// let go while the MCU sends.
//
// MODES = 1 with DIV: the mode's width at DIV ns a sample (rtl/fast_divide.v), the start's bits
// 23:0. Part 1 must come at that rate; a rate over the core's way (about 310 MB/s) must come
// slower and drop whole blocks, said. A slow rate (a block over 10 us) takes 3 blocks in part 1
// and goes to the stop.
//
// PACKED = 1 (with MODES = 1): the packer at a word a clock (gateware/packer/rtl/word_packer.v).
// Blocks may then be runs (their samples counted from their tokens, and with the inputs checked
// sample by sample as the plain ones), a block may hold any number of samples, a drop is of any
// number of words, and the capture's last block may hold samples. The rate of part 1 is checked
// as for plain blocks, by the samples the blocks say they hold against the time they took, so a
// block of runs or one the packer sent for its age counts for what is in it.
// PERIOD (with PATTERN = 1): the start's word 9, the test pattern that changes every PERIOD
// samples (rtl/fast_divide.v); 0 the stream pattern. Parts 2 and 3 then only where the pattern
// does not pack (PERIOD 0 or 1).
//
// Every sample of the pattern is checked here too, so that a run on a computer without the
// reference decoder still finds a wrong sample.
//
// RELEASE = 1 (with MODES = 1, PACKED = 1): the first release's build. Its report is read field by
// field as the design sends it and must offer the stock analyser's stream rates and no more.
//
// With MODES = 1 the status words after the report are read each time: which settings are in force.
// Before the first start come a trigger table, outputs, a light frame, a start with a wrong CRC and
// a table of another version. The builds take none of them (TAKES = 0, rtl/fast_settings.v) and must
// count them as refused; with TAKES = 7 the first three nonces come back. A start of 12 words
// (RELEASE = 1) gives its nonce back, a shorter one none. sim/check_settings.sh has the frames in
// every shape; this is their way through the design.
//
// NOISE = 1 (with PATTERN = 0): a signal that does not pack. All 32 inputs change at random every
// nanosecond, and every channel must be what its input was at the sample's time, for one place of
// the capture's start in the signal. Parts 2 and 3 then run for the inputs too.
//
// RECOVER = 1 (with MEMORY = 1 and a signal that does not pack): part 2 is a link that takes
// nothing for the time of 24 blocks (48 with the pattern and changes when needed), with room for 32
// in the memory, and then goes on: nothing may be dropped, the memory must run empty again and the blocks after that go past it.
//
// TRIGGER = 1 (with RELEASE = 1, TAKES = 1, instead of the three parts): captures that wait for the
// trigger of a table sent before them, one for each place the trigger's sample can have in a word.
// With the test pattern the table names every bit of the sample to fire on, so the capture must
// begin exactly 250 words before that one; on the inputs it is a rise of input 3, which no lane
// map here captures below 32 lanes. Block 0 must be the 250 words before the trigger's sample,
// block 1 must begin with it and carry flag bit 5, and no block may say a drop. Besides: a table
// that comes while a capture runs is refused; the status says fired, and the levels; a stop
// while it waits gives the empty last block alone, and the status says how far it got; and, with a
// signal that does not pack, a trigger right after a capture that left the memory full, and one after a
// start that broke off a capture which ran with the memory empty. The blocks
// of each capture of the pattern go to a file of their own, named by the sample it fired on.
//
// CHANGES = 1 (with RELEASE = 1): the build whose packer makes blocks of changes in place of blocks of
// runs (issue #250). Its report has another name and says so; a block
// of changes is read here as packed-stream.md says ("Blocks of changes") and then checked as a plain
// one of as many words. Every pattern packs then, also one that changes at every sample; only noise
// fills the memory. sim/changes_spy.v writes down what the packer took and made, for the reference.
//
// PLAIN_FROM under 1,920 (with CHANGES = 1): changes when needed. The memory then counts as filling from
// 8 blocks and as emptied under 2 (512 MB have 32 and 4 MiB), and the design's own word for it is held
// against what goes in and out of the memory in every clock, and what the packer is told against that.
// With RECOVER = 1 the link must count as keeping up, as behind once the memory filled that far, and
// as keeping up again after it ran empty. Which blocks then come plain the reference says.
//
// SET_LEVELS = 1: the design is built with other levels, and the start names these.
//
// SWITCH = 1 (with changes when needed and the stream pattern, instead of the three parts): short captures one after the other in
// which the link's word turns all the time: by the memory, with a start's levels of one block or of
// one and two, and by force at any clock, from every clock to every block or two. Each is stopped at
// a random moment, two after a pause of the link that fills the memory and drops samples. Every sample is checked as always, and the turns
// must have come where they could do harm: at the second block, at the last one, within a block, and
// between the stop and the last block, each both ways.
//
// WIDE = 1 (with CHANGES = 1): the blocks go to the memory 128 bits a clock (gateware/packer/rtl/
// wide_packer.v). Nothing may then be dropped in part 1 at the doubled rates either, 512 MB/s of blocks
// that do not pack; for that no block may go past the memory while another waits behind it, as long as samples come. The memory
// gives 320 MB/s to the link's buffers, so it needs room for the rest: MEMORY_BITS = 13.
//
// FULL = 1 (with NOISE = 1, a mode of 512 MB/s and a memory of 2^MEMORY_BITS words, 2 MB at 17, instead of
// parts 2 and 3): the link takes READ MB/s. Every sample must be whole until the memory is full, so for
// what it holds over the 512 - READ that stay in it; then drops must be said, and after the stop every
// block comes, the last one too. The path of 32 bits must fail this.
//
// HELD_UP = 1 (with MEMORY = 1): the memory's reads are held up again and again for up to 511 clocks. Only
// then does a block find a buffer free while others wait in the memory, which it must not overtake.
//
// UNCALIBRATED = 1 (with NOISE = 1): the design is told that the memory never calibrated. Every block then
// goes past it, whatever waits behind, and with too few credits samples are dropped and said.
//
// It ends with "PASS" or stops at the first thing that is wrong.

`timescale 1ns / 1ps
`default_nettype none

module fast_tb;

    parameter PATTERN = 1;
    parameter MEMORY = 0;
    // 1: the design takes its mode from the start (rtl/fast_modes.v), and MODE is the one asked
    // for; 0: the build's one mode, 8 lanes at 250 MS/s (MODE must be 0)
    parameter MODES = 0;
    parameter MODE = 0;
    // with MODES = 1 and modes 0 to 3: the nanoseconds a sample takes (rtl/fast_modes.v), 0 for
    // the mode's own (its top rate)
    parameter DIV = 0;
    parameter PACKED = 0;
    parameter PERIOD = 0;
    parameter RELEASE = 0;
    parameter CHANGES = 0;
    parameter PLAIN_FROM = 1920;
    localparam NEEDED = CHANGES != 0 && PLAIN_FROM < 1920;
    localparam PRESSED_LOG = 9, EASED_LOG = 7;          // 512 and 128 words of 16 bytes, 64 a block
    localparam PRESSED_FROM = 1 << PRESSED_LOG, EASED_BELOW = 1 << EASED_LOG;
    parameter SET_LEVELS = 0;
    parameter SWITCH = 0;
    parameter WIDE = 0;
    parameter MEMORY_BITS = 11;     // the memory holds 2^MEMORY_BITS words of 16 bytes
    localparam MEMORY_BLOCKS = 1 << MEMORY_BITS - 6;
    parameter FULL = 0;
    parameter READ = 300;           // MB/s the link takes, with FULL = 1
    parameter HELD_UP = 0;
    parameter UNCALIBRATED = 0;
    localparam HELD = MEMORY != 0 && UNCALIBRATED == 0;     // the memory takes blocks up
    localparam [31:0] START_TOP = 32'd384 | (SET_LEVELS == 0 ? 32'd0
                                : PLAIN_FROM / 128 << 14 | PRESSED_LOG << 18 | EASED_LOG << 23);
    localparam STALL = NEEDED && PATTERN != 0 ? 48 : 24;    // blocks' time, with RECOVER = 1
    parameter [2:0] TAKES = 3'd0;   // the settings frames the design takes (fast_design.v)
    parameter NOISE = 0;
    parameter RECOVER = 0;
    parameter TRIGGER = 0;
    // word 10 of the starts, the lanes in use (0: all). With it the walking one is only on their
    // inputs, and on 3, the trigger's; the others are low, or with SPARE = 1 noise
    parameter [31:0] LANES_USED = 32'd0;
    parameter SPARE = 0;
    // 16: the design for the DLA-16 Plus (dla16/), whose lane map names inputs 0 to 15 only. The
    // pins 16 to 31 still move, and nothing of them may be seen.
    parameter INPUTS = 32;
    localparam [31:0] USED = LANES_USED == 32'd0 ? 32'hFFFF_FFFF : LANES_USED;
    // the signal does not pack: with too few credits the memory fills, and then blocks drop
    localparam BUSY = PACKED == 0 || PERIOD == 1 && CHANGES == 0 || NOISE != 0;
    localparam WORDS = 256;
    // the pattern packs: parts 2 and 3, which need the memory to fill, are left out
    localparam PACKS = PACKED != 0 && (PERIOD > 1 || CHANGES != 0 && PATTERN != 0);
    // the mode's start word 0, blocks' width code, block samples to a word, sample times in a
    // block sample, channels, nanoseconds a sample takes (rtl/fast_modes.v)
    localparam [31:0] START_WORD = (MODE == 0 ? 32'h0200_0000 : MODE == 1 ? 32'h0100_0000
                                 : MODE == 2 ? 32'h0000_0000 : MODE == 3 ? 32'h0300_0000
                                 : MODE == 4 ? 32'h0700_0000 : MODE == 5 ? 32'h0B00_0000
                                 : MODE == 6 ? 32'h0300_0001 : 32'h0000_0008) | DIV;
    localparam [1:0] WCODE = MODE == 0 ? 2'd0 : MODE == 1 ? 2'd1 : MODE == 2 || MODE == 7 ? 2'd2 : 2'd3;
    localparam K = WCODE == 2'd0 ? 4 : WCODE == 2'd1 ? 2 : WCODE == 2'd2 ? 1 : 8;
    localparam TIMES = MODE == 4 ? 2 : MODE == 5 ? 4 : 1;
    localparam CH = 32 / K / TIMES;
    localparam NS = DIV != 0 ? DIV
                  : MODE == 0 ? 4 : MODE == 1 ? 8 : MODE == 2 ? 16 : MODE == 3 ? 2 : MODE == 7 ? 8 : 1;
    // the time a full block takes, and whether the mode is more than the core's way to the link
    // takes (about 310 MB/s of samples; a mode has 4,000 / (NS K TIMES) MB/s): then its blocks
    // come slower than the rate, and at 500 MB/s (FLOOD) the FIFO drops within part 1, at 400
    // (32 lanes at 100 MS/s) only later
    localparam BLOCK_NS = 250 * K * TIMES * NS;
    localparam OVER = NS * K * TIMES < 13;
    localparam FLOOD = NS * K * TIMES < 9;
    // a slow rate: 3 blocks in part 1 and no part 2 or 3 (the credits of part 2 would not fall
    // behind the blocks)
    localparam SLOW = BLOCK_NS > 10000;
    localparam FIRST = SLOW ? 3 : 60;
    localparam WAIT = 100000 + (FIRST + 2) * BLOCK_NS / 20;
    // the walking one's step: 4 ns, or a sample's time where that is longer or does not divide 4
    // (where the first rise seen could be up to a sample late)
    localparam STEP = NS > 4 || 4 % NS != 0 ? NS : 4;
    // part 2's credits, one every 20 us: enough to fill the memory at the mode's rate
    localparam ROUNDS = NOISE != 0 && BLOCK_NS > 6000 ? 40 : BLOCK_NS > 8000 ? 48 * BLOCK_NS / (20000 - BLOCK_NS)
                      : BLOCK_NS > 4000 ? 12 * BLOCK_NS / 4000 : 12;

    reg clk = 1'b0;
    always #10 clk = ~clk;  // 50 MHz, rising at 10 ns
    reg mclk = 1'b0;
    always #4.1667 mclk = ~mclk;  // the MCU's 120 MHz, unrelated

    reg         mcu_ready = 1'b0;
    reg         credit = 1'b0;
    reg         mcu_request = 1'b0;
    reg         mcu_valid = 1'b0;
    reg         mcu_drive = 1'b0;
    reg  [31:0] mcu_out = 32'd0;
    reg  [31:0] pins = 32'd0;
    wire [3:0]  to_mcu;
    wire [31:0] mcu_data;
    wire        led_red_n, led_green_n, led_blue_n;
    wire [3:0]  pwm_out;
    wire        threshold_level, threshold_sign;

    wire         mem_clk, mem_ready, mem_calibrated;
    wire         mem_wr_valid, mem_wr_ready, mem_rd_valid, mem_rd_ready, mem_empty;
    wire [127:0] mem_wr_data, mem_rd_data;
    wire         given_valid, given_ready;  // the memory's reads, as the memory has them
    reg          held_up = 1'b0;
    integer      held_for = 0;
    always @(negedge mem_clk) if (HELD_UP != 0) begin
        if (held_for == 0) begin
            held_up = !held_up;
            held_for = $random & 511;
        end else held_for = held_for - 1;
    end
    assign mem_rd_valid = given_valid && !held_up;
    assign given_ready = mem_rd_ready && !held_up;
    reg          memory_gone = 1'b0;     // with UNCALIBRATED = 1, once the first reports have come
    generate
        if (MEMORY != 0) begin : with_memory
            memory_buffer #(.WORD_BITS(MEMORY_BITS)) memory (
                .clk_50m(clk), .clk(mem_clk), .ready(mem_ready), .calibrated(mem_calibrated),
                .wr_valid(mem_wr_valid), .wr_data(mem_wr_data), .wr_ready(mem_wr_ready),
                .rd_valid(given_valid), .rd_data(mem_rd_data), .rd_ready(given_ready),
                .empty(mem_empty),
                .ddr_ck_p(), .ddr_ck_n(), .ddr_cke(), .ddr_reset_n(), .ddr_cs_n(), .ddr_ras_n(),
                .ddr_cas_n(), .ddr_we_n(), .ddr_odt(), .ddr_ba(), .ddr_a(), .ddr_dm(),
                .ddr_dqs_p(), .ddr_dqs_n(), .ddr_dq());
        end else begin : without_memory
            assign {mem_clk, mem_ready, mem_calibrated, mem_wr_ready, given_valid, mem_empty} = 6'd0;
            assign mem_rd_data = 128'd0;
        end
    endgenerate

    fast_design #(
        .LANES(8),
        .DIVIDE(4),
        .PATTERN(PATTERN),
        .SIM(1),
        .TICK_BITS(8),              // the light: red for 256 clocks, a blink as long on as off
        .MEMORY(MEMORY),
        .MODES(MODES),
        .PACKED(PACKED),
        .FLUSH_BITS(12),
        .RELEASE(RELEASE),
        .CHANGES(CHANGES),
`ifdef WIDE_PATH
        .WIDE(WIDE),
`endif
        .PLAIN_FROM(SET_LEVELS != 0 ? 1024 : PLAIN_FROM),
        .PRESSED_LOG(SET_LEVELS != 0 ? 21 : PRESSED_LOG),
        .EASED_LOG(SET_LEVELS != 0 ? 18 : EASED_LOG),
        .TAKES(TAKES)
    ) dut (
        .clk_50m(clk),
        .from_mcu({credit, mcu_ready, mcu_valid, mcu_request, mclk}),
        .to_mcu(to_mcu),
        .mcu_data(mcu_data),
        .led_red_n(led_red_n),
        .led_green_n(led_green_n),
        .led_blue_n(led_blue_n),
        .pwm_out(pwm_out),
        .threshold_level(threshold_level),
        .threshold_sign(threshold_sign),
        .input_a(pins),
        .clk_mem(mem_clk),
        .clk_mem_ready(mem_ready),
        .mem_wr_valid(mem_wr_valid),
        .mem_wr_data(mem_wr_data),
        .mem_wr_ready(mem_wr_ready),
        .mem_rd_valid(mem_rd_valid),
        .mem_rd_data(mem_rd_data),
        .mem_rd_ready(mem_rd_ready),
        .mem_empty(mem_empty && !memory_gone),
        .mem_ok(mem_calibrated && !memory_gone)
    );

    wire link_clock = to_mcu[0];
    wire request = to_mcu[1];
    wire valid = to_mcu[2];
    wire our_ready = to_mcu[3];
    assign mcu_data = mcu_drive ? mcu_out : 32'bz;

    integer frames = 0;
    integer out;
    real    began, took;            // when the first block came, and how long until the 60th
    reg  [63:0] began_index = 64'd0, took_samples = 64'd0;    // samples (indexes) over that time
    real    want;

    task fail(input [8*90-1:0] why);
        begin
            $display("FAIL at %0t ps, frame %0d: %0s", $time, frames, why);
            $finish;
        end
    endtask

    // ---- CRC-32 byte by byte, lowest byte of a word first ----
    reg [31:0] crc;
    task crc_byte(input [7:0] value);
        integer bit;
        begin
            crc = crc ^ {24'd0, value};
            for (bit = 0; bit < 8; bit = bit + 1)
                crc = crc[0] ? (crc >> 1) ^ 32'hEDB8_8320 : crc >> 1;
        end
    endtask
    task crc_word(input [31:0] value);
        begin
            crc_byte(value[7:0]);
            crc_byte(value[15:8]);
            crc_byte(value[23:16]);
            crc_byte(value[31:24]);
        end
    endtask

    // ---- the lane map of the inputs' run: 16 lanes, of which the mode reads the first; with
    // 32 lanes lane i is input i ----
    reg [4:0] map [0:31];
    reg [4:0] input_of [0:31];
    integer   lane_at;
    initial begin
        map[0] = 5'd5;  map[1] = 5'd31; map[2] = 5'd0;  map[3] = 5'd17;
        map[4] = 5'd9;  map[5] = 5'd2;  map[6] = 5'd24; map[7] = 5'd12;
        map[8] = 5'd1;  map[9] = 5'd30; map[10] = 5'd16; map[11] = 5'd8;
        map[12] = 5'd23; map[13] = 5'd7; map[14] = 5'd15; map[15] = 5'd22;
        if (INPUTS == 16) begin
            map[0] = 5'd5;  map[1] = 5'd15; map[2] = 5'd0;  map[3] = 5'd1;
            map[4] = 5'd9;  map[5] = 5'd2;  map[6] = 5'd8;  map[7] = 5'd12;
            map[8] = 5'd3;  map[9] = 5'd14; map[10] = 5'd10; map[11] = 5'd11;
            map[12] = 5'd7; map[13] = 5'd13; map[14] = 5'd4; map[15] = 5'd6;
        end
        // 32 lanes take every input as it is, whatever the map says
        for (lane_at = 0; lane_at < 32; lane_at = lane_at + 1) input_of[lane_at] = CH == 32 ? lane_at : map[lane_at];
    end

    // ---- the frame that comes from the design, its words as the MCU's block takes them ----
    integer    count = 0;
    reg [31:0] words [0:WORDS + 1];

    // ---- the release build's report (rtl/fast_release_report.v), against the stock's rates ----
    // the words of the frame from words[1] on; `calibrated` as the memory was when it was asked
    function integer stock_mhz(input integer index);    // the stock's rate table, in MS/s
        case (index)
            0: stock_mhz = 1;     1: stock_mhz = 2;     2: stock_mhz = 4;     3: stock_mhz = 5;
            4: stock_mhz = 10;    5: stock_mhz = 20;    6: stock_mhz = 25;    7: stock_mhz = 40;
            8: stock_mhz = 50;    9: stock_mhz = 100;   10: stock_mhz = 125;  11: stock_mhz = 200;
            12: stock_mhz = 250;  13: stock_mhz = 500;  14: stock_mhz = 1000;
            default: stock_mhz = 0;
        endcase
    endfunction
    task check_release_report(input calibrated);
        integer at, tag, length, body, width, top, seen;
        begin
            if (words[1] !== 32'h4452_0100) fail("the release report does not start with its mark and layout 1");
            if (count - 2 != words[2] + 3 + 6) fail("the release report and its status are not as long as they say");
            seen = 0;
            at = 3;
            while (at < words[2] + 3) begin
                tag = words[at] >> 16;
                length = words[at] & 16'hFFFF;
                body = at + 1;
                if (tag > 31 || seen[tag]) fail("the release report has a field twice, or one nobody knows");
                seen[tag] = 1'b1;
                case (tag)
                    1: if (INPUTS == 16) begin
                        if (words[body] !== "tsaf" || words[body + 1] !== "ald " || length != (PATTERN != 0 ? 5 : 3)
                            || words[body + 2] !== (PATTERN != 0 ? "p 61" : {16'd0, "61"})
                            || PATTERN != 0 && (words[body + 3] !== "etta" || words[body + 4] !== {16'd0, "nr"}))
                            fail("the report does not have the name of the build for the DLA-16 Plus");
                    end else if (NEEDED) begin
                        if (words[body] !== "tsaf" || words[body + 1] !== "een " || length != (PATTERN != 0 ? 6 : 4) - 1
                            || words[body + 2] !== (PATTERN != 0 ? " ded" : {8'd0, "ded"})
                            || PATTERN != 0 && (words[body + 3] !== "ttap" || words[body + 4] !== {8'd0, "nre"}))
                            fail("the report does not have the name of the build with changes when needed");
                    end else if (CHANGES != 0) begin
                        if (words[body] !== "tsaf" || words[body + 1] !== "ahc " || words[body + 2] !== "segn"
                            || length != 5 || words[body + 3] !== (PATTERN != 0 ? "tap " : "set ")
                            || words[body + 4] !== (PATTERN != 0 ? "nret" : {24'd0, "t"}))
                            fail("the report does not have the name of the build with changes");
                    end else if (words[body] !== "tsaf" || words[body + 1] !== "ler " || words[body + 2] !== "esae"
                           || length != (PATTERN != 0 ? 5 : 3)
                           || PATTERN != 0 && (words[body + 3] !== "tap " || words[body + 4] !== "nret"))
                        fail("the release report does not have the release's name");
                    2: if (length != 1 || words[body] !== {8'd0, 8'd0, 8'd9, 8'd0})
                        fail("the release report is not version 0.9.0");
                    3: if (length != 2 || words[body] !== 32'd1_000_000_000 || words[body + 1] !== 32'd1000)
                        fail("the release report does not count in ns down to 1 MS/s");
                    4: begin
                        // 4 lanes to 500 MS/s, with the folds of 2 and 1; 8 to 250; 16 to 125; 32 to 50
                        // a DLA-16 Plus has no 32 lanes
                        if (length != (INPUTS == 16 ? 3 : 4)) fail("the release report does not have the four widths");
                        for (width = 0; width < length; width = width + 1) begin
                            top = width == 0 ? 500 : width == 1 ? 250 : width == 2 ? 125 : 50;
                            if (words[body + width][7:0] !== (8'd4 << width)
                                || words[body + width][15:8] !== (width == 0 ? 8'h04 : 8'h00)
                                || words[body + width][31:16] * top != 1000)
                                fail("a width's top in the release report is not the stock's");
                        end
                    end
                    5: if (length != 1 || words[body] !== (INPUTS == 16 ? 32'h0000_0110 : 32'h0000_0120))
                        fail("the release report does not offer any of its inputs");
                    7: if (length != 2 || words[body] !== {30'd0, calibrated, 1'b1} || words[body + 1] !== 32'd512)
                        fail("the release report does not say how the memory is");
                    8: fail("the release report offers rates that pack");
                    // 16 levels to 255, inputs not captured seen, folded too; 250 words before
                    9: if (length != 2 || words[body] !== {8'd0, 8'h03, 8'd255, 8'd16} || words[body + 1] !== 32'd250)
                        fail("the release report does not say its trigger");
                    13: begin
                        // every rate of the stock's table and no other, each a whole number of ns
                        if (length != 1 || words[body] !== 32'h0000_7FFF) fail("the release report's rates are not the stock's");
                        for (width = 0; width < 15; width = width + 1)
                            if (1000 % stock_mhz(width) != 0) fail("a rate offered is not a whole number of ns");
                    end
                    11: if (length != 3 || words[body] !== 32'd4 || words[body + 1] !== 32'd5000 || words[body + 2] !== 32'h0FFF_FFFF)
                            fail("the release report does not say its four outputs in units of 5 ns");
                    12: if (length != 3 || words[body] !== 32'd1 || words[body + 1] !== 32'd6 || words[body + 2] !== 32'd1)
                            fail("the release report does not say settings version 1, six status words and lanes in use");
                    15: if (CHANGES == 0 || length != 1 || words[body] !== (NEEDED ? 32'd3 : 32'd1))
                            fail("the report does not say, or should not say, that blocks of changes come");
                    // which a Logica from before the changes does not take
                    14: if (CHANGES == 0 || length != 1 || words[body] !== 32'd2)
                            fail("the report does not say, or should not say, interface 2");
                    16: if (length != 1 || words[body] !== (INPUTS == 16 ? 32'h0000_00FC : 32'h0000_00FA))
                            fail("the release report does not name the model it was built for");
                    default: fail("the release report has a field the release does not have");
                endcase
                at = body + length;
            end
            if (at != words[2] + 3) fail("a field runs past the end of the release report");
            if (seen != (1 << 1 | 1 << 2 | 1 << 3 | 1 << 4 | 1 << 5 | 1 << 7 | 1 << 9 | 1 << 11 | 1 << 12 | 1 << 13 | 1 << 16 | (CHANGES != 0 ? 1 << 14 | 1 << 15 : 0)))
                fail("the release report leaves a field out");
            crc = 32'hFFFF_FFFF;
            for (at = 1; at < words[2] + 3; at = at + 1) crc_word(words[at]);
            if (words[words[2] + 3] !== ~crc) fail("the release report's checksum is wrong");
        end
    endtask

    // ---- the status words after the report (devices/fnirsi-dla/docs/packed-stream.md) ----
    reg  [15:0] start_nonce = 16'd0;        // what must be in force
    reg  [15:0] table_nonce = 16'd0;
    reg  [15:0] outputs_nonce = 16'd0;
    reg  [3:0]  outputs_on = 4'd0;
    integer     refused = 0;
    reg  [31:0] trigger_said = 32'd0;
    task check_status;
        integer at;
        begin
            at = words[2] + 4;              // the frame's header, then the report with its checksum
            if (count != at + 6 + 1) fail("the status words do not end the report's frame");
            if (words[at] !== 32'h4453_0000) fail("the status does not begin with its mark");
            if (words[at + 1] !== {table_nonce, start_nonce}) fail("the status has another start's or table's nonce");
            if (words[at + 2] !== {12'd0, outputs_on, outputs_nonce}) fail("the status has other outputs");
            if (words[at + 3] !== trigger_said) fail("the status does not say how far the trigger is");
            if (words[at + 4] !== refused) fail("the status does not count the frames refused");
            if (words[at + 5] !== (words[at] ^ words[at + 1] ^ words[at + 2] ^ words[at + 3] ^ words[at + 4]))
                fail("the status's XOR is wrong");
        end
    endtask

    // ---- every block, as the layout says ----
    reg  [63:0] next_index = 64'd0;     // where the next block must begin, or later with bit 4
    integer     number = 0;             // the block number due
    integer     samples_said_dropped = 0;
    integer     blocks_dropped = 0;     // blocks with bit 4
    reg         ended = 1'b0;           // the last block came
    reg         cut_short = 1'b0;       // the block before held fewer than 250 words
    integer     phase = -1;             // p of the walking one in ns, once a lane rose
    reg  [31:0] bits_before;            // the channels of the sample time before, in the block
    reg  [31:0] blk [0:WORDS - 1];

    // ---- with CHANGES = 1: a block of changes as the words of samples it holds ----
    reg  [31:0] long [0:131071];
    function [31:0] word_of(input integer at);      // word `at` of samples of the block, plain or not
        word_of = blk[0][6] ? long[at] : blk[4 + at];
    endfunction
    function [3:0] group(input integer at);         // group `at` of the payload
        group = blk[4 + at / 8] >> (4 * (at % 8));
    endfunction
    integer blocks_of_changes = 0;
    task read_changes(input integer used, input integer held);
        integer at, stop, to, gap, apart, bit, i;
        reg [7:0]  mask;
        reg [31:0] change, last, before;
        reg        going;
        begin
            apart = 1 << blk[254][30:28];
            if (blk[254][31]) fail("word 254 of a block of changes has bit 31 set");
            if (apart != CH) fail("a block of changes compares samples at another distance than the channels");
            if (used == 0 || held == 0 || held > 131072) fail("a block of changes without samples, or too many");
            blocks_of_changes = blocks_of_changes + 1;
            long[0] = blk[4];
            to = 0;
            at = 8;
            stop = 8 * used;
            last = 32'd0;
            before = 32'd0;
            going = 1'b1;
            while (going && at + 1 < stop) begin
                if (group(at) == 4'd0 && group(at + 1) == 4'd0) begin
                    going = 1'b0;
                    if (stop - at >= 8) fail("a block of changes says more words are used than are");
                    for (i = at; i < stop; i = i + 1) if (group(i) != 4'd0) fail("something after the end of the changes");
                end else begin
                    gap = group(at);
                    at = at + 1;
                    if (gap == 12) begin
                        gap = 12 + group(at);
                        at = at + 1;
                    end else if (gap == 13) begin
                        gap = 28 + group(at) + 16 * group(at + 1);
                        at = at + 2;
                    end else if (gap >= 14) begin
                        gap = (gap == 14 ? 284 : 65820) + group(at) + 16 * group(at + 1) + 256 * group(at + 2)
                            + 4096 * group(at + 3);
                        at = at + 4;
                    end
                    change = 32'd0;
                    case (group(at))
                        4'd1: change = last;
                        4'd2: change = before;
                        4'd3: begin
                            mask = {group(at + 2), group(at + 1)};
                            at = at + 2;
                            for (i = 0; i < 8; i = i + 1) if (mask[i]) begin
                                at = at + 1;
                                if (group(at) == 4'd0) fail("a group that is said to have changed has not");
                                change[4 * i +: 4] = group(at);
                            end
                        end
                        4'd8, 4'd9, 4'd10, 4'd11, 4'd12, 4'd13, 4'd14, 4'd15: begin
                            i = group(at) - 8;
                            at = at + 1;
                            change[4 * i +: 4] = group(at);
                        end
                        default: fail("what changed is said by a code without a meaning");
                    endcase
                    at = at + 1;
                    if (at > stop) fail("a change runs past the words used");
                    if (change == 32'd0) fail("a change that is none");
                    if (to + gap + 1 >= held) fail("the changes are of more words than the block holds");
                    for (i = 0; i <= gap; i = i + 1) begin
                        for (bit = 0; bit < 32; bit = bit + 1)
                            long[to + 1][bit] = (i == gap && change[bit])
                                              ^ (bit < apart ? long[to][32 - apart + bit] : long[to + 1][bit - apart]);
                        to = to + 1;
                    end
                    before = last;
                    last = change;
                end
            end
            while (to + 1 < held) begin
                for (bit = 0; bit < 32; bit = bit + 1)
                    long[to + 1][bit] = bit < apart ? long[to][32 - apart + bit] : long[to + 1][bit - apart];
                to = to + 1;
            end
        end
    endtask

    // ---- the test pattern's channels at sample time n: the stream pattern (n with bit 10 set,
    // else n with its low 10 bits 0), or the whole periods before n (the folds take no period) ----
    function [31:0] pattern_at(input [63:0] n);
        reg [63:0] value;
        begin
            value = PERIOD != 0 && TIMES == 1 ? n / PERIOD : n[10] ? n : {n[63:10], 10'd0};
            pattern_at = value & ((64'd1 << CH) - 1) & USED;
        end
    endfunction

    // ---- the noise: the 32 inputs in nanosecond m, and the channels at sample time n when the
    // capture's first sample was taken in nanosecond p ----
    function [31:0] noise(input [31:0] m);
        reg [31:0] x;
        begin
            x = (m + 32'd1) * 32'h9E37_79B1;
            x = (x ^ (x >> 15)) * 32'h85EB_CA77;
            noise = x ^ (x >> 13);
        end
    endfunction
    function [31:0] noise_at(input [63:0] n, input integer p);
        reg [31:0] pins_then;
        integer    c;
        begin
            pins_then = noise(n * NS + p);
            noise_at = 32'd0;
            for (c = 0; c < CH; c = c + 1) noise_at[c] = USED[c] && pins_then[input_of[c]];
        end
    endfunction
    integer noise_checked = 0;          // sample times
    integer step = 0;                   // of the signal on the inputs (below)
    // the one p, up to now, at which the first 8 words of a plain block are the noise
    task find_noise(input [63:0] first);
        integer p, at, same;
        reg [31:0] seen;
        begin
            for (p = 0; p < step && phase < 0; p = p + 1) begin
                same = 1;
                for (at = 0; at < 8 * K * TIMES && same; at = at + 1) begin
                    seen = (word_of(at / (K * TIMES)) >> (CH * (at % (K * TIMES)))) & ((64'd1 << CH) - 1);
                    if (seen !== noise_at(first * TIMES + at, p)) same = 0;
                end
                if (same) phase = p;
            end
            if (phase < 0) fail("no start of the capture makes its samples the noise on the inputs");
        end
    endtask

    // with TRIGGER = 1: this capture waits; the pattern's sample time it begins at; and input 3 at
    // sample time n of it, from the inputs' phase
    reg         waits = 1'b0;
    reg  [63:0] pattern_from = 64'd0;
    integer     runs_before = 0, plain_before = 0;
    function input_3(input integer n);
        reg [31:0] pins_then;
        begin
            pins_then = noise(n * NS + phase);
            input_3 = NOISE != 0 ? pins_then[3] : ((n * NS + phase) / STEP) % 32 == 3;
        end
    endfunction

    // ---- SWITCH = 1: how often the link's word turned at a block, at a capture's second and last
    // block, within one and back, and between the stop and the capture's end ----
    integer at_a_block [0:1], at_the_second [0:1], at_the_last [0:1], at_the_stop [0:1], kinds_turned [0:1];
    integer and_back = 0, way;
    reg     stopping = 1'b0;
    reg     kind_was = 1'b0;
    initial for (way = 0; way < 2; way = way + 1) begin
        at_a_block[way] = 0; at_the_second[way] = 0; at_the_last[way] = 0;
        at_the_stop[way] = 0; kinds_turned[way] = 0;
    end

    task check_block;
        integer i, used, held, count, lane, s, t, at_ns, at_sample, runs_left;
        reg [63:0] n;
        reg [7:0] flags;
        reg [63:0] first;
        reg [31:0] sample;
        reg [31:0] bits;
        begin
            flags = blk[0][7:0];
            if (blk[0][31:8] !== 24'h4C5001) fail("a block without the mark and version 1");
            if (flags[1:0] !== WCODE || flags[2] && PACKED == 0) fail("a block that is not plain, or not the mode's width");
            if (CHANGES != 0 && flags[2]) fail("a block of runs from the build with changes");
            if (flags[7:6] !== 2'b00 && (CHANGES == 0 || flags[7:6] !== 2'b01)) fail("a flag is set that this design never sets");
            if (flags[5] !== (waits && number == 1)) fail("the trigger's flag is not on the block after the first");
            if (ended) fail("a block after the last");
            if (blk[1] !== number) fail("the block number does not follow");
            first = {blk[3], blk[2]};
            used = blk[254][7:0];
            count = blk[254][31:16];
            if (waits && flags[4]) fail("a block of a triggered capture says samples were dropped");
            if (flags[5] && first !== 250 * K) fail("the trigger's block is not 250 words into the capture");
            if (waits && number == 0 && used != 0) begin
                if (flags[2] || flags[6]) runs_before = runs_before + 1; else plain_before = plain_before + 1;
            end
            if (!flags[6] && blk[254][15:8] !== 8'd0) fail("word 254 has bits 15:8 set");
            if (used > 250) fail("more than 250 words of samples");
            if (flags[2]) begin
                // runs: the samples are the tokens' counts
                if (count != 0) fail("a block of runs says a number of samples");
                count = 0;
                for (i = 0; i < used; i = i + (WCODE == 2'd2 ? 2 : 1))
                    count = count + (WCODE == 2'd2 ? blk[5 + i] + 1 : (blk[4 + i] >> (32 / K)) + 1);
            end else if (flags[6]) begin
                held = blk[254][27:8];
                count = K * held;
                // (the last block may be empty)
                if (used > 0 && used <= 250) read_changes(used, held);
                else if (used != 0 || held != 0) fail("a block of changes says other words than samples");
            end else if (count != K * used) fail("the samples are not the width's to a word");
            // the words of samples, or of tokens
            if (!flags[6]) held = used;
            for (i = 4 + used; i < 254; i = i + 1)
                if (blk[i] !== 32'd0) fail("a word that is not used is not 0");
            crc = 32'hFFFF_FFFF;
            for (i = 0; i < 255; i = i + 1) crc_word(blk[i]);
            if (blk[255] !== ~crc) fail("the block's CRC-32 is wrong");
            if (flags[4]) begin
                if (first <= next_index) fail("a block says samples were dropped, and none were");
                // the FIFO drops whole blocks: 250 words of K samples; the packer any words
                if ((first - next_index) % (PACKED != 0 ? K : 250 * K) != 0)
                    fail("samples were dropped that are not whole blocks");
                samples_said_dropped = samples_said_dropped + (first - next_index);
                blocks_dropped = blocks_dropped + 1;
            end else if (first !== next_index) begin
                fail("a block does not begin where the one before ended");
            end
            // a block short of 250 words is only the one a stop ends, right before the last
            if (PACKED == 0 && cut_short && !flags[3]) fail("a block was cut short, and not by the stop");
            cut_short = used < 250 && !flags[3];
            if (flags[3]) begin
                if (used != 0 && PACKED == 0) fail("the last block holds samples");
                ended = 1'b1;
            end else if (used == 0) begin
                fail("a block with no samples that is not the last");
            end
            // the inputs: the walking one on the channels of the map. Sample time n is at
            // n * NS ns; channel c must be high exactly when (n * NS + p) / STEP mod 32 is its
            // input, for one p over the whole capture, found where a channel first rises.
            if (PATTERN == 0 && NOISE == 0) begin
                bits_before = 32'd0;
                at_sample = 0;
                for (i = 0; i < held; i = i + (flags[2] && WCODE == 2'd2 ? 2 : 1)) begin
                    // a plain word's K samples, or a token's run of one value
                    runs_left = flags[2] ? (WCODE == 2'd2 ? blk[5 + i] + 1 : (blk[4 + i] >> (32 / K)) + 1) : K;
                    for (s = 0; s < runs_left; s = s + 1) begin
                        sample = flags[2] ? blk[4 + i] & ((64'd1 << (32 / K)) - 1)
                                          : (word_of(i) >> ((32 / K) * s)) & ((64'd1 << (32 / K)) - 1);
                        for (t = 0; t < TIMES; t = t + 1) begin
                            n = (first + at_sample) * TIMES + t;
                            at_ns = (n * NS) % (32 * STEP);
                            bits = (sample >> (CH * t)) & ((64'd1 << CH) - 1);
                            if (phase < 0 && (at_sample > 0 || t > 0)) begin
                                for (lane = 0; lane < CH; lane = lane + 1)
                                    if (bits[lane] && !bits_before[lane])
                                        phase = (input_of[lane] * STEP - at_ns + 32 * STEP) % (32 * STEP);
                            end
                            if (phase >= 0) begin
                                for (lane = 0; lane < CH; lane = lane + 1)
                                    if (bits[lane] !== (USED[lane] && ((at_ns + phase) / STEP) % 32 == input_of[lane]))
                                        fail("a channel is not the input the map names for it");
                            end
                            bits_before = bits;
                        end
                        at_sample = at_sample + 1;
                    end
                end
            end
            // the test pattern, or the noise on the inputs: every sample time of a plain word's K
            // samples or of a token's run
            if (PATTERN != 0 || NOISE != 0) begin
                if (NOISE != 0 && phase < 0 && held >= 8 && !flags[2]) find_noise(first);
                at_sample = 0;
                for (i = 0; i < held; i = i + (flags[2] && WCODE == 2'd2 ? 2 : 1)) begin
                    runs_left = flags[2] ? (WCODE == 2'd2 ? blk[5 + i] + 1 : (blk[4 + i] >> (32 / K)) + 1) : K;
                    for (s = 0; s < runs_left; s = s + 1) begin
                        sample = flags[2] ? blk[4 + i] & ((64'd1 << (32 / K)) - 1)
                                          : (word_of(i) >> ((32 / K) * s)) & ((64'd1 << (32 / K)) - 1);
                        for (t = 0; t < TIMES; t = t + 1) begin
                            bits = (sample >> (CH * t)) & ((64'd1 << CH) - 1);
                            if (PATTERN != 0) begin
                                if (bits !== pattern_at(pattern_from + (first + at_sample) * TIMES + t)) fail("a sample is not the test pattern's");
                            end else if (phase >= 0) begin
                                if (bits !== noise_at((first + at_sample) * TIMES + t, phase))
                                    fail("a sample of the noise is not what the inputs were");
                                noise_checked = noise_checked + 1;
                            end
                        end
                        at_sample = at_sample + 1;
                    end
                end
            end
            if (flags[5] && PATTERN == 0) begin
                if (phase < 0) fail("the block before the trigger's does not say where the signal is");
                if (!input_3(250 * K * TIMES) || input_3(250 * K * TIMES - 1))
                    fail("the trigger's sample is not one where input 3 rises");
            end
            if (number > 0 && !flags[6] != kind_was) kinds_turned[!flags[6]] = kinds_turned[!flags[6]] + 1;
            kind_was = !flags[6];
            next_index = first + count;
            number = number + 1;
        end
    endtask

    // ---- the receiving end ----
    reg        expect_report = 1'b0;    // the next frame is the design's report
    integer    reports = 0;
    integer    report_words = 0;
    integer    report_first, report_second;
    integer    since_request = 0;
    reg        in_frame = 1'b0;
    integer    word;

    always @(posedge link_clock) begin
        if (request && (!mcu_request || mcu_ready)) begin
            since_request = since_request + 1;
            if (since_request > 2) mcu_ready <= 1'b1;
        end else begin
            since_request = 0;
            mcu_ready <= 1'b0;
        end

        if (valid) begin
            if (!mcu_ready) fail("valid without the MCU's ready");
            if (mcu_drive) fail("both ends drive the data lines");
            if (^mcu_data === 1'bx) fail("a word with a line not driven");
            if (count > WORDS + 1) fail("the frame is too long");
            words[count] = mcu_data;
            count = count + 1;
            in_frame = 1'b1;
        end else if (mcu_drive && ^mcu_data === 1'bx) begin
            fail("both ends drive the data lines while the MCU sends");
        end else if (MEMORY == 0 && !mcu_drive && mcu_data !== 32'bz) begin
            // with the memory the probe shows between frames (PROBE = 2)
            fail("the data lines are driven outside a frame");
        end

        if (!request && in_frame && expect_report) begin
            // the report: a header that says 3, its words, the frame's CRC
            if (words[0][25:0] !== 26'd3) fail("the report's frame does not say 3 in its free bits");
            crc = 32'hFFFF_FFFF;
            for (word = 0; word < count - 1; word = word + 1) crc_word(words[word]);
            if (words[count - 1] !== ~crc) fail("the report frame's CRC is wrong");
            if (reports < 2) for (word = 1; word < count - 1; word = word + 1)
                $fdisplay(reports == 0 ? report_first : report_second, "%08x", words[word]);
            report_words = count - 2;
            if (RELEASE != 0) check_release_report(reports != 0 && !memory_gone);
            check_status;
            reports = reports + 1;
            expect_report = 1'b0;
            in_frame = 1'b0;
            count = 0;
        end else if (!request && in_frame) begin
            if (count != WORDS + 2) fail("the frame does not have a header, 256 payload words and a CRC");
            if (words[0][25:0] !== frames[25:0]) fail("the header's free bits are not the frame's count");
            crc = 32'hFFFF_FFFF;
            for (word = 0; word < WORDS + 1; word = word + 1) crc_word(words[word]);
            if (words[WORDS + 1] !== ~crc) fail("the frame's CRC is wrong");
            for (word = 1; word <= WORDS; word = word + 1) begin
                $fdisplay(out, "%08x", words[word]);
                blk[word - 1] = words[word];
            end
            check_block;
            // when a block came and the sample after its last, which check_block has left in next_index
            if (frames == 0) begin began = $realtime; began_index = next_index; end
            if (frames == FIRST - 1) begin took = $realtime - began; took_samples = next_index - began_index; end
            frames = frames + 1;
            in_frame = 1'b0;
            count = 0;
        end
    end

    // ---- the signal outputs, every 5 ns: low, but for those a frame switched on (settings_frames,
    // below), which begin within 300 ns and then never miss a step of their period of 200 units, 100
    // of them high, whatever starts, stops and triggers do ----
    reg  [3:0]  signals = 4'd0;         // on, as the last frame taken says
    integer     signal_at [0:3];        // the unit in the period, -1 before it began
    integer     signal_waits = 0;       // units since that frame
    integer     signal_units = 0;
    integer     o;
    task signal_unit;
        begin
            signal_waits = signal_waits + 1;
            for (o = 0; o < 4; o = o + 1) begin
                if (^pwm_out[o] === 1'bx) fail("a signal output is not driven");
                if (!signals[o]) begin
                    signal_at[o] = -1;
                    if (pwm_out[o] && signal_waits > 60) fail("a signal output that is off is not low");
                end else if (signal_at[o] < 0) begin
                    if (pwm_out[o]) signal_at[o] = 1;
                    else if (signal_waits > 60) fail("a signal output did not begin");
                end else begin
                    if (pwm_out[o] !== (signal_at[o] < 100)) fail("a signal output missed its step");
                    signal_at[o] = (signal_at[o] + 1) % 200;
                    signal_units = signal_units + 1;
                end
            end
        end
    endtask
    always @(posedge dut.clk) #2.5 signal_unit;
    always @(negedge dut.clk) #2.5 signal_unit;

    task wait_frames(input integer target, input integer limit);
        integer clocks;
        begin
            clocks = 0;
            while (frames < target && clocks < limit) begin
                @(negedge clk);
                clocks = clocks + 1;
            end
            if (frames < target) fail("a frame that was asked for did not come");
        end
    endtask

    // ---- the MCU sends: request, our ready, 10 periods, then header, words, CRC ----
    integer mcu_frames = 0;
    reg [31:0] payload [0:15];
    reg        crc_broken = 1'b0;       // the frame goes with a wrong CRC
    task mcu_send(input [25:0] user, input integer count);
        integer at, waited;
        reg [31:0] value;
        reg [31:0] sum;
        begin
            @(negedge mclk);
            while (mcu_ready) @(negedge mclk);
            mcu_request = 1'b1;
            waited = 0;
            while (!our_ready) begin
                @(negedge mclk);
                waited = waited + 1;
                if (waited > 20000) fail("no ready for the MCU's frame");
            end
            repeat (10) @(negedge mclk);
            sum = 32'hFFFF_FFFF;
            for (at = 0; at < count + 2; at = at + 1) begin
                if (at == 0) value = {2'b00, mcu_frames[3:0], user};
                else if (at <= count) value = payload[at - 1];
                if (at == count + 1) value = ~sum ^ {31'd0, crc_broken};
                else begin
                    crc = sum;
                    crc_word(value);
                    sum = crc;
                end
                mcu_drive = 1'b1;
                mcu_out = value;
                mcu_valid = 1'b1;
                @(negedge mclk);
            end
            mcu_valid = 1'b0;
            mcu_drive = 1'b0;
            @(negedge mclk);
            mcu_request = 1'b0;
            mcu_frames = mcu_frames + 1;
            repeat (4) @(negedge mclk);
        end
    endtask

    // ---- the light of the release's build, against the table of #241: orange until the light frame
    // (settings_frames), then white; over both purple while it captures, blue or dark while that
    // waits for the trigger, red for 256 clocks from a drop on. Not judged in the few clocks after
    // a change ----
    reg         light_said = 1'b0;
    reg         light_dropped = 1'b0;
    wire        light_waits = TRIGGER != 0 && dut.run && dut.trigger_state === 2'd1;
    reg  [2:0]  light_was = 3'd0;
    integer     light_quiet = 0;            // clocks since something changed
    integer     light_drop = 1000;          // clocks since the last drop
    reg  [6:0]  light_seen = 7'd0;          // red, dark while waiting, blue, purple, white, orange's two
    wire [2:0]  lit = ~{led_red_n, led_green_n, led_blue_n};
    always @(negedge dut.clk) if (TAKES[2] && dut.clk_ready) begin
        light_was <= {light_said, dut.run, light_waits};
        light_quiet = light_was != {light_said, dut.run, light_waits} ? 0 : light_quiet + 1;
        light_drop = dut.blk_lost ? 0 : light_drop + 1;
        if (dut.blk_lost) light_dropped = 1'b1;
        if (light_drop < 250) begin
            if (light_drop > 5 && lit !== 3'b100) fail("the light is not red after a drop");
            if (light_drop > 5) light_seen[6] = 1'b1;
        end else if (light_drop > 270 && light_quiet > 20) begin
            if (light_waits) begin
                if (lit === 3'b000) light_seen[5] = 1'b1;
                else if (lit === 3'b001) light_seen[4] = 1'b1;
                else fail("the light does not say that it waits");
            end else if (dut.run) begin
                if (lit !== 3'b101) fail("the light does not say that it captures");
                light_seen[3] = 1'b1;
            end else if (light_said) begin
                if (lit !== 3'b111) fail("the light does not say ready");
                light_seen[2] = 1'b1;
            end else begin
                if (lit !== 3'b110 && lit !== 3'b100) fail("the light is not orange before a light frame");
                light_seen[lit[1]] = 1'b1;
            end
        end
    end

    // the last frame of a run: all off, and they are and stay low
    task signals_off;
        integer at;
        begin
            payload[0] = 32'h5678_0001;
            for (at = 1; at < 9; at = at + 1) payload[at] = 32'd0;
            if (MODES != 0) mcu_send(26'd5, 9);
            signals = 4'd0;
            signal_waits = 0;
            repeat (1000) @(negedge clk);
            if (pwm_out !== 4'b0000) fail("a signal output is not low after the frame that switched all off");
            if (TAKES[1] && signal_units < 4000) fail("the signal outputs were not watched");
            if (TAKES[2] && light_seen[3:0] !== 4'b1111) fail("the light did not show orange, white and purple");
            if (TAKES[2] && TRIGGER != 0 && light_seen[5:4] !== 2'b11) fail("the light did not blink while it waited");
            if (TAKES[2] && light_dropped && !light_seen[6]) fail("the light did not show the drops");
            if (!TAKES[1] && signal_units != 0) fail("a signal output ran in a build without them");
        end
    endtask

    // ---- a describe frame, one credit, its report ----
    task describe;
        integer waited;
        begin
            payload[0] = 32'd0;
            expect_report = 1'b1;
            mcu_send(26'd3, 1);
            repeat (20) @(negedge clk);
            credit = ~credit;
            waited = 0;
            while (expect_report && waited < 20000) begin
                @(negedge clk);
                waited = waited + 1;
            end
            if (expect_report) fail("no report came for a describe");
            repeat (100) @(negedge clk);
            // (after a capture nothing is armed, and credits that found no block are still owed)
            if (TRIGGER == 0 && !ended && (!dut.core.armed || dut.core.go)) fail("the report's credit began sampling");
            if (TRIGGER == 0 && !ended && dut.core.owed !== 8'd0) fail("a credit is owed after the report");
        end
    endtask

    // ---- the settings frames before the first start (above) ----
    task settings_frames;
        integer at;
        begin
            for (at = 1; at < 12; at = at + 1) payload[at] = 32'd0;
            payload[0] = 32'h1234_0101;                             // one level, once, every input low
            payload[1] = 32'd1;
            mcu_send(26'd4, 9);
            if (TAKES[0]) table_nonce = 16'h1234; else refused = refused + 1;
            payload[0] = 32'h2345_0501;                             // outputs 0 and 2 on, period 200
            for (at = 1; at < 9; at = at + 1) payload[at] = at % 2 == 1 ? 32'd200 : 32'd100;
            mcu_send(26'd5, 9);
            if (TAKES[1]) begin
                outputs_nonce = 16'h2345;
                outputs_on = 4'b0101;
                signals = 4'b0101;
                signal_waits = 0;
            end else refused = refused + 1;
            payload[0] = 32'h3456_0101;                             // the light: ready
            mcu_send(26'd6, 1);
            if (TAKES[2]) light_said = 1'b1; else refused = refused + 1;
            payload[11] = 32'hDEAD_0000;                            // a start, its CRC wrong
            crc_broken = 1'b1;
            mcu_send(26'd1, 12);
            crc_broken = 1'b0;
            payload[0] = 32'h4567_0102;                             // a table of version 2
            payload[1] = 32'd1;
            for (at = 2; at < 9; at = at + 1) payload[at] = 32'd0;
            mcu_send(26'd4, 9);
            refused = refused + 2;
        end
    endtask

    // ---- an outputs frame while a capture runs, as the firmware sends one: of outputs 0 and 2, which
    // are on, 0 must go on without a step, 2 goes off and 1 on, or back again. The blocks of the
    // capture are checked as ever ----
    integer outputs_changed = 0;
    task change_outputs;
        integer at;
        begin
            if (!dut.core.running) fail("no capture runs while the outputs are changed");
            outputs_changed = outputs_changed + 1;
            payload[0] = {16'h6000 + outputs_changed[15:0], 5'd0, outputs_changed[0] ? 3'b011 : 3'b101, 8'd1};
            for (at = 1; at < 9; at = at + 1) payload[at] = at % 2 == 1 ? 32'd200 : 32'd100;
            mcu_send(26'd5, 9);
            if (TAKES[1]) begin
                {outputs_nonce, outputs_on} = {payload[0][31:16], payload[0][11:8]};
                signals = outputs_on;
                signal_waits = 0;
            end else refused = refused + 1;
        end
    endtask

    // ---- the inputs: a walking one in steps of STEP ns, or noise in steps of 1, between the I/O
    // clock's edges ----
    reg [31:0] pins_used = 32'hFFFF_FFFF;
    integer    used_at;
    initial begin
        #0.5;
        if (LANES_USED != 32'd0) begin
            pins_used = 32'd8;
            for (used_at = 0; used_at < CH; used_at = used_at + 1)
                if (LANES_USED[used_at]) pins_used[input_of[used_at]] = 1'b1;
        end
        forever begin
            pins = NOISE != 0 ? noise(step) : 32'd1 << (step % 32) & pins_used | (SPARE != 0 ? noise(step) & ~pins_used : 32'd0);
            step = step + 1;
            #(NOISE != 0 ? 1 : STEP);
        end
    end

    // ---- the FIFO: how full it ever was, and what was dropped (by it, or by the packer) ----
    wire [31:0] fifo_lost;
    wire        fifo_overrun;
    wire [31:0] fifo_fill_now;
    localparam  FIFO_AW = 11;
    generate
        if (CHANGES != 0) begin : changes_fifo
            wire new_block, block_easy;             // the packer begins a block, and is told so for it
            if (WIDE != 0) begin : rows
                // its slots take the place of the FIFO
                wire [3:0] full = dut.packing_wide.packer.filling.slot_full;
                assign fifo_lost = dut.packing_wide.packer.lost;
                assign fifo_overrun = 1'b0;
                assign fifo_fill_now = 256 * (full[0] + full[1] + full[2] + full[3]);
                assign new_block = dut.packing_wide.packer.filling.new_block;
                assign block_easy = dut.packing_wide.packer.filling.s3_easy;
                changes_spy #(.WORDS(4)) spy (
                    .clk(dut.clk_word), .active(dut.gate_active), .in_valid(dut.gate_valid), .in_word(dut.gate_word),
                    .in_cut(dut.gate_cut), .in_easy(dut.easy_met[1]), .lost(fifo_lost),
                    .out_clk(dut.clk), .restart(dut.restart),
                    .out_valid(dut.row_valid && dut.row_ready), .out_words(dut.row_data));
                // going past the memory takes longer than a block takes to come at the doubled rates. After
                // a stop none come: there the capture's last, empty block may wait behind the one before.
                reg went_past = 1'b0, behind = 1'b0;    // `straight`, and a block behind, a clock ago
                always @(posedge dut.clk) begin
                    went_past <= dut.core.straight;
                    behind <= dut.core.staged > 8'd64
                        || dut.packing_wide.packer.sender.made_seen != dut.packing_wide.packer.sender.sent;
                    if (dut.core.straight && !went_past && dut.mem_ok && behind && dut.core.running)
                        fail("a block goes past the memory although another waits behind it");
                end
            end else begin : words
                assign fifo_lost = dut.packing_changes.packer.lost;
                assign fifo_overrun = dut.packing_changes.fifo.overrun;
                assign fifo_fill_now = (dut.packing_changes.fifo.w_bin - dut.packing_changes.fifo.r_bin) & ((1 << (FIFO_AW + 1)) - 1);
                assign new_block = dut.packing_changes.packer.new_block;
                assign block_easy = dut.packing_changes.packer.s3_easy;
                changes_spy spy (
                    .clk(dut.clk_word), .active(dut.gate_active), .in_valid(dut.gate_valid), .in_word(dut.gate_word),
                    .in_cut(dut.gate_cut), .in_easy(dut.easy_met[1]), .lost(fifo_lost),
                    .out_clk(dut.clk_word), .restart(1'b0),
                    .out_valid(dut.packing_changes.packed_valid), .out_words(dut.packing_changes.packed_word));
            end
            // with SWITCH = 1: where the link's word turned, [1] to keeping up and [0] to behind
            integer begun = 0, within = 0;
            reg     easy_was = 1'b0, told_was = 1'b0, last_turned = 1'b0, active_was = 1'b0;
            always @(posedge dut.clk_word) if (SWITCH != 0) begin
                if (dut.gate_active && new_block) begin
                    last_turned = begun > 0 && block_easy != easy_was;
                    easy_was = block_easy;
                    if (last_turned) at_a_block[easy_was] = at_a_block[easy_was] + 1;
                    if (last_turned && begun == 1) at_the_second[easy_was] = at_the_second[easy_was] + 1;
                    begun = begun + 1;
                    within = 0;
                end else if (dut.easy_met[1] != told_was && begun > 0) begin
                    within = within + 1;
                    if (within == 2) and_back = and_back + 1;
                    if (stopping && dut.gate_active)
                        at_the_stop[dut.easy_met[1]] = at_the_stop[dut.easy_met[1]] + 1;
                end
                if (active_was && !dut.gate_active) begin
                    if (last_turned) at_the_last[easy_was] = at_the_last[easy_was] + 1;
                    last_turned = 1'b0;
                    begun = 0;
                end
                active_was = dut.gate_active;
                told_was = dut.easy_met[1];
            end
        end else if (PACKED != 0) begin : packed_fifo
            assign fifo_lost = dut.packing.packer.lost;
            assign fifo_overrun = dut.packing.fifo.overrun;
            assign fifo_fill_now = (dut.packing.fifo.w_bin - dut.packing.fifo.r_bin) & ((1 << (FIFO_AW + 1)) - 1);
        end else begin : plain_fifo
            assign fifo_lost = dut.plain.fifo.lost;
            assign fifo_overrun = dut.plain.fifo.overrun;
            assign fifo_fill_now = (dut.plain.fifo.w_bin - dut.plain.fifo.r_bin) & ((1 << (FIFO_AW + 1)) - 1);
        end
    endgenerate
    // ---- with changes when needed: that the design calls the link pressed when it should ----
    reg [31:0] start_top = START_TOP;       // word 1 of the starts
    integer pressed_from = PRESSED_FROM, eased_below = EASED_BELOW;
    integer unforced_for = 9;               // clocks since `pressed` was forced last (SWITCH = 1)
    integer mem_holds = 0, mem_held = 0;    // after the last clock, and after the one before
    reg     due = 1'b1;
    always @(posedge mem_clk) if (NEEDED) begin
        if (unforced_for < 4) unforced_for = unforced_for + 1;
        else if (dut.pressed !== due) fail("the design does not say rightly whether the link keeps up");
        if (!mem_calibrated || memory_gone || mem_held >= pressed_from) due = 1'b1;
        else if (mem_held < eased_below) due = 1'b0;
        mem_held = mem_holds;
        mem_holds = mem_holds + (mem_wr_valid && mem_wr_ready) - (mem_rd_valid && mem_rd_ready);
    end

    // what the packer is told follows within three of its clocks
    integer told_for = 0, turns = 0;
    reg     told = 1'b0, pressed_then = 1'b1;
    always @(posedge dut.clk_word) if (NEEDED) begin
        told_for = dut.pressed === pressed_then ? told_for + 1 : 0;
        pressed_then = dut.pressed;
        if (told_for > 3 && dut.easy_met[1] !== !dut.pressed) fail("the packer is not told whether the link keeps up");
        if (dut.easy_met[1] !== told) turns = turns + 1;
        told = dut.easy_met[1];
    end

    integer fill;
    integer most_fill = 0;
    always @(posedge dut.clk) begin
        fill = fifo_fill_now;
        if (fill > most_fill) most_fill = fill;
    end

    // ---- with the memory: blocks on each way, and the most it held ----
    integer straight_blocks = 0;
    integer memory_blocks = 0;
    reg     straight_before = 1'b0;
    reg     offering_before = 1'b0;
    always @(posedge dut.clk) begin
        straight_before <= dut.core.straight;
        offering_before <= dut.core.offering;
        if (dut.core.straight && !straight_before) straight_blocks = straight_blocks + 1;
        if (dut.core.offering && !offering_before) memory_blocks = memory_blocks + 1;
    end

    integer round;
    integer straight_then;
    reg [8*200-1:0] path;
    integer fast_fill;

    // ---- TRIGGER = 1: a table, a capture that waits, and its stop ----
    localparam IN_WORD = K * TIMES;     // the divider's samples in a word
    reg [15:0] nonce = 16'h7000;
    // a table that fires on `target` of the pattern (all 32 inputs as there), or where input 3
    // rises; `never`: after that a level that no sample completes
    task send_table(input [31:0] target, input never, input taken);
        integer at;
        begin
            nonce = nonce + 16'd1;
            for (at = 0; at < 16; at = at + 1) payload[at] = at < 5 ? 32'd0 : 32'h2222_2222;
            payload[0] = {nonce, 8'd1 + {7'd0, never}, 8'd1};
            payload[1] = 32'h0000_0101;
            if (PATTERN != 0) for (at = 0; at < 32; at = at + 1)
                payload[5 + at / 8][4 * (at % 8) +: 4] = {3'd0, target[at]};
            else payload[5] = 32'h2222_3222;
            // bit 31 rises in no pattern here, and on the inputs never do all 32 change at once
            if (PATTERN != 0) payload[12] = 32'h3222_2222;
            else if (never) for (at = 9; at < 13; at = at + 1) payload[at] = 32'h5555_5555;
            mcu_send(26'd4, never ? 13 : 9);
            if (taken) table_nonce = nonce; else refused = refused + 1;
        end
    endtask
    task start_waiting(input waiting);
        begin
            waits = waiting;
            frames = 0;
            number = 0;
            next_index = 64'd0;
            ended = 1'b0;
            phase = -1;
            nonce = nonce + 16'd1;
            for (lane_at = 0; lane_at < 12; lane_at = lane_at + 1) payload[lane_at] = 32'd0;
            payload[0] = START_WORD;
            payload[1] = start_top;
            if (PATTERN == 0) for (lane_at = 0; lane_at < 16; lane_at = lane_at + 1)
                payload[6 + lane_at / 6] = payload[6 + lane_at / 6] | {27'd0, map[lane_at]} << (5 * (lane_at % 6));
            payload[9] = PERIOD;
            payload[10] = LANES_USED;
            payload[11] = {nonce, 15'd0, waiting};
            mcu_send(26'd1, 12);
            start_nonce = nonce;
            repeat (200) @(negedge clk);
        end
    endtask
    task stop_and_end;
        begin
            payload[0] = 32'd0;
            mcu_send(26'd2, 1);
            for (round = 0; round < 400 && !ended; round = round + 1) begin
                credit = ~credit;
                repeat (100) @(negedge clk);
            end
            if (!ended) fail("the last block did not come after the stop");
            repeat (100) @(negedge clk);
        end
    endtask
    // a capture that no credit empties until the memory is full, and its stop
    task fill_memory;
        begin
            round = fifo_lost;
            credit = ~credit;
            while (fifo_lost == round) repeat (100) @(negedge clk);
            payload[0] = 32'd0;
            mcu_send(26'd2, 1);
            repeat (100) @(negedge clk);
            if (dut.held < (MEMORY_BLOCKS - 2) * 64) fail("the older capture did not fill the memory");
        end
    endtask
    reg [8*220-1:0] capture_path;
    // ---- SWITCH = 1 ----
    integer dice = 32'h2026_1226;
    reg     turning = 1'b0, pausing = 1'b0;
    integer turn_most = 1, turn_left = 0;
    always @(negedge mem_clk) if (turning) begin
        unforced_for = 0;
        if (turn_left == 0) begin
            // (while the link pauses mostly as keeping up: plain blocks fill the memory soonest)
            turn_left = {$random(dice)} % (pausing && !dut.pressed ? 60 : turn_most);
            if (dut.pressed) force dut.pressed = 1'b0; else force dut.pressed = 1'b1;
        end else turn_left = turn_left - 1;
    end
    localparam BLOCK_CLOCKS = BLOCK_NS / 20;    // of the 50 MHz
    integer capture, clocks_left, gap;
    // 48 captures, and up to 144 until the word has turned at every place that has to be seen: how
    // the dice meet the blocks depends on every clock before them, the report's length too
    reg     turned_everywhere = 1'b0;
    task switching;
        begin
            for (capture = 0; capture < 48 || !turned_everywhere && capture < 144; capture = capture + 1) begin
                // every third one by the memory: one block, one and two, or the build's levels
                if (capture % 3 == 0) begin
                    turning = 1'b0;
                    @(negedge mem_clk);
                    release dut.pressed;
                    eased_below = capture % 9 == 6 ? EASED_BELOW : 64;
                    pressed_from = capture % 9 == 6 ? PRESSED_FROM : capture % 9 == 3 ? 128 : 64;
                    start_top = 32'd384 | (capture % 9 == 6 ? 32'd0
                                         : 32'd6 << 23 | (capture % 9 == 3 ? 32'd7 : 32'd6) << 18);
                end else begin
                    turn_most = capture % 6 == 1 ? 3 : capture % 6 == 2 ? 60 : 2 * BLOCK_NS / 10;
                    turning = 1'b1;
                end
                if (PATTERN != 0) begin
                    $fclose(out);
                    $sformat(capture_path, "%0s_%0d", path, capture);
                    out = $fopen(capture_path, "w");
                end
                start_waiting(1'b0);
                credit = ~credit;
                clocks_left = 2 * BLOCK_CLOCKS + {$random(dice)} % ((capture % 3 == 0 ? 16 : 10) * BLOCK_CLOCKS);
                if (capture == 31 || capture == 47) begin
                    pausing = 1'b1;
                    turn_most = 2 * BLOCK_NS / 10;
                    gap = fifo_lost;
                    while (fifo_lost == gap) repeat (BLOCK_CLOCKS) @(negedge clk);
                    pausing = 1'b0;
                end
                while (clocks_left > 0) begin
                    gap = 1 + {$random(dice)} % (capture % 3 == 0 ? 3 * BLOCK_CLOCKS : 2 * BLOCK_CLOCKS);
                    repeat (gap) @(negedge clk);
                    clocks_left = clocks_left - gap;
                    credit = ~credit;
                end
                stopping = 1'b1;
                stop_and_end;
                stopping = 1'b0;
                if (samples_said_dropped != K * fifo_lost)
                    fail("the samples the blocks say were dropped are not the words the FIFO dropped");
                turned_everywhere = and_back != 0;
                for (gap = 0; gap < 2; gap = gap + 1)
                    if (at_the_second[gap] == 0 || at_the_last[gap] == 0 || at_the_stop[gap] == 0 || kinds_turned[gap] == 0)
                        turned_everywhere = 1'b0;
            end
            $display("the link's word turned to keeping up %0d times at a block, %0d at the second, %0d at the last, %0d after the stop",
                     at_a_block[1], at_the_second[1], at_the_last[1], at_the_stop[1]);
            $display("the link's word turned to behind %0d times at a block, %0d at the second, %0d at the last, %0d after the stop",
                     at_a_block[0], at_the_second[0], at_the_last[0], at_the_stop[0]);
            $display("the link's word turned and back within a block %0d times; the blocks turned plain %0d times and to changes %0d times",
                     and_back, kinds_turned[1], kinds_turned[0]);
            for (gap = 0; gap < 2; gap = gap + 1)
                if (at_the_second[gap] == 0 || at_the_last[gap] == 0 || at_the_stop[gap] == 0 || kinds_turned[gap] == 0)
                    fail("the link's word did not turn at every place");
            if (and_back == 0) fail("the link's word did not turn and back within a block");
            if (fifo_lost == 0) fail("nothing was dropped although the link paused");
            if (fifo_overrun) fail("a word of a block that was begun found the FIFO full");
            $fclose(out);
            signals_off;
            $display("PASS: %0d captures while the link's word turned; the FIFO dropped %0d words, the blocks said %0d samples dropped",
                     capture, fifo_lost, samples_said_dropped);
            $finish;
            #1;
        end
    endtask
    // ---- FULL = 1: from part 1 on a link of READ MB/s ----
    real    full_from, whole_for, whole_due;
    integer held_then, blocks_then;
    task full_memory;
        begin
            full_from = $realtime;
            held_then = dut.held;
            while (fifo_lost == 0) begin
                credit = ~credit;
                for (round = 0; round < 51200 / READ && fifo_lost == 0; round = round + 1) @(negedge clk);
                if ($realtime - full_from > 40.0e6) fail("noise that the link cannot take dropped nothing");
            end
            whole_for = $realtime - full_from;
            // (a run of writes or reads of the controller is 32 words)
            if (dut.held < 64 * (MEMORY_BLOCKS - 1)) fail("samples were dropped although the memory had room");
            if (samples_said_dropped != 0) fail("a block says samples were dropped before any were");
            // what it holds, in bytes, over 1,024 a block's time less what the link takes (MB/s: 1,000 bytes a us)
            whole_due = 16.0 * ((1 << MEMORY_BITS) - held_then) / (1024.0 / BLOCK_NS - READ / 1000.0);
            $display("part 2: whole for %0.2f ms with %0d MB/s taken, %0.2f calculated; then the memory of %0.2f MB was full",
                     whole_for / 1.0e6, READ, whole_due / 1.0e6, 16.0e-6 * (1 << MEMORY_BITS));
            if (whole_for < 0.97 * whole_due) fail("the noise was not whole for as long as the memory lasts");
            // 200 blocks' time more, in which the memory stays full
            blocks_then = frames;
            for (round = 0; round < 200; round = round + 1) begin
                credit = ~credit;
                repeat (51200 / READ) @(negedge clk);
            end
            if (frames < blocks_then + 190) fail("the blocks did not go on while the memory was full");
            if (dut.held < 64 * (MEMORY_BLOCKS - 2)) fail("the memory did not stay full");
        end
    endtask
    integer place, fires_on;
    task triggered;
        begin
            for (place = 0; place < IN_WORD; place = place + 1) begin
                // a sample at this place: with the stream pattern one with bit 10 set, whose value no
                // other has; with a period its first; and not always in the first word there is
                fires_on = 250 * IN_WORD + (place % 3) * 7 * IN_WORD + place;
                if (PERIOD > 1 && TIMES == 1) fires_on = (fires_on + PERIOD - 1) / PERIOD * PERIOD;
                else if (PERIOD == 0 || TIMES != 1) while (fires_on[10] == 1'b0) fires_on = fires_on + IN_WORD;
                if (NOISE != 0 || PERIOD == 1 && CHANGES == 0) begin
                    // an older capture, which no credit empties until the memory is full
                    start_waiting(1'b0);
                    if (place == 0) begin
                        fill_memory;
                        // a stop while a start still empties it: nothing is sampled after it
                        start_waiting(1'b0);
                        credit = ~credit;
                        payload[0] = 32'd0;
                        mcu_send(26'd2, 1);
                        if (!dut.core.restarting_here) fail("the start was done before the stop came");
                        for (round = 0; round < 20000 && dut.core.restarting_here; round = round + 1) @(negedge clk);
                        if (dut.core.restarting_here) fail("the start does not end");
                        repeat (200) @(negedge clk);
                        if (dut.core.running) fail("a stop while the start emptied the memory was lost");
                        start_waiting(1'b0);
                        fill_memory;
                    end else if (dut.core.running) fail("a capture ran without a credit");
                    if (place == 1) begin
                        // a start while one runs and the memory is empty: nothing of it comes any more
                        if (PATTERN != 0) begin
                            $fclose(out);       // the capture before has its file to itself
                            out = $fopen(path, "w");
                        end
                        for (round = 0; round < 3; round = round + 1) begin
                            credit = ~credit;
                            repeat (25) @(negedge clk);
                        end
                        wait_frames(3, WAIT);
                        if (!dut.core.running) fail("the older capture does not run");
                        start_waiting(1'b0);
                        if (dut.core.running) fail("the older capture runs on after a start");
                    end
                end
                send_table(PERIOD > 0 && TIMES == 1 ? fires_on / PERIOD : fires_on, 1'b0, 1'b1);
                pattern_from = fires_on - 250 * IN_WORD;
                if (PATTERN != 0) begin
                    $fclose(out);
                    $sformat(capture_path, "%0s.%0d", path, fires_on);
                    out = $fopen(capture_path, "w");
                end
                trigger_said = 32'd0;
                start_waiting(1'b1);
                describe;               // the nonces, before the first credit
                for (round = 0; round < 12; round = round + 1) begin
                    credit = ~credit;
                    repeat (25) @(negedge clk);
                end
                // (an older capture is thrown away first: sampling begins when the memory is empty)
                for (round = 0; round < 20000 && !dut.run; round = round + 1) @(negedge clk);
                if (!dut.run) fail("the capture did not begin");
                repeat (10) @(negedge clk);
                change_outputs;         // while it waits for its trigger
                send_table(32'd0, 1'b0, 1'b0);
                wait_frames(4, WAIT + 20 * BLOCK_NS / 20);
                stop_and_end;
                trigger_said = 32'h0000_0102;
                describe;
            end
            // a stop while it waits for a second level
            if (PATTERN != 0) begin
                $fclose(out);           // the last capture's file is whole
                out = $fopen(path, "w");
            end
            pattern_from = 64'd0;
            send_table(PERIOD > 0 && TIMES == 1 ? fires_on / PERIOD : fires_on, 1'b1, 1'b1);
            trigger_said = 32'd0;
            start_waiting(1'b1);
            for (round = 0; round < 12; round = round + 1) begin
                credit = ~credit;
                repeat (25) @(negedge clk);
            end
            repeat ((3 * BLOCK_NS + fires_on * NS) / 20 + 2000) @(negedge clk);
            if (frames != 0) fail("a block came before the trigger");
            stop_and_end;
            if (frames != 1 || next_index != 64'd0) fail("a stop while waiting did not give the empty last block alone");
            trigger_said = 32'h0000_0101;
            describe;
            // and one without a trigger after all of these
            if (PATTERN != 0) begin
                $fclose(out);
                out = $fopen(path, "w");
            end
            trigger_said = 32'd0;
            start_waiting(1'b0);
            for (round = 0; round < 12; round = round + 1) begin
                credit = ~credit;
                repeat (25) @(negedge clk);
            end
            wait_frames(3, WAIT + 20 * BLOCK_NS / 20);
            stop_and_end;
            describe;
            $fclose(out);
            signals_off;
            $display("PASS: %0d triggered captures, the 250 words before as runs in %0d, plain in %0d",
                     IN_WORD, runs_before, plain_before);
            $finish;
            #1;
        end
    endtask

    initial begin
        if (!$value$plusargs("blocks=%s", path)) path = "blocks.hex";
        out = $fopen(path, "w");

        // the clocks start: the PLLs lock, the I/O clocks open
        repeat (300) @(negedge clk);
        if (!dut.word_ready || !dut.clk_ready) fail("the clocks did not start");

        // the builds with the modes answer a describe frame with their report: as if the
        // memory were not calibrated (the stand-in calibrates at once, so the core is told so),
        // then as it is; the report's credit begins no sampling
        if (MODES != 0) begin
            report_first = $fopen("report_0.hex", "w");
            report_second = $fopen("report_1.hex", "w");
            round = 0;
            while (!mem_calibrated && round < 20000) begin
                @(negedge clk);
                round = round + 1;
            end
            force dut.core.calibrated_met = 2'b00;
            describe;
            release dut.core.calibrated_met;
            $fclose(report_first);
            repeat (20) @(negedge clk);
            settings_frames;
            describe;
            $fclose(report_second);
            if (frames != 0) fail("a block came for a describe");
            $display("reports: %0d words each, before and after the memory calibrated", report_words);
        end
        if (MEMORY != 0) begin
            round = 0;
            while (!mem_calibrated && round < 20000) begin
                @(negedge clk);
                round = round + 1;
            end
            if (!mem_calibrated) fail("the memory did not start");
        end
        #3 memory_gone = UNCALIBRATED != 0;     // between the clocks' edges
        if (dut.core.lanes_given) fail("a lane map before a start");
        if (TRIGGER != 0) triggered;
        if (SWITCH != 0) switching;

        // a start for the mode, the threshold at duty 384; for the inputs with the lane map in
        // words 6 to 8 (16 lanes, of which the mode reads the first) and a trigger that waits
        // for nothing
        payload[0] = START_WORD;
        payload[1] = start_top;
        payload[2] = 32'd0; payload[3] = 32'd0; payload[4] = 32'd0; payload[5] = 32'd0;
        payload[6] = 32'd0; payload[7] = 32'd0; payload[8] = 32'd0; payload[9] = PERIOD;
        for (lane_at = 0; lane_at < 16; lane_at = lane_at + 1)
            payload[6 + lane_at / 6] = payload[6 + lane_at / 6] | {27'd0, map[lane_at]} << (5 * (lane_at % 6));
        if (PATTERN == 0 && CH != 32 && INPUTS == 32 && (payload[6] !== 32'h0498_83E5 || payload[7][9:0] !== 10'h198))
            fail("the testbench's lane map is not what the protocol crate packs");
        // the test pattern takes no map; a start with its period in word 9 carries words 6 to 8 as 0
        if (PATTERN != 0) begin
            payload[6] = 32'd0; payload[7] = 32'd0; payload[8] = 32'd0;
        end
        payload[10] = LANES_USED;
        payload[11] = 32'hBEEF_0000;
        mcu_send(26'd1, RELEASE != 0 ? 12 : PATTERN != 0 ? (PERIOD != 0 ? 10 : 2) : 9);
        repeat (200) @(negedge clk);
        if (PATTERN == 0 && (!dut.core.lanes_given || dut.map_here[39:0] !== {map[7], map[6], map[5], map[4], map[3], map[2], map[1], map[0]}))
            fail("the start's lane map did not arrive");
        if (MODES != 0 && dut.core.start_word !== START_WORD) fail("the start's word 0 did not arrive");
        if (PATTERN != 0 && dut.core.lanes_given) fail("a lane map from a start without one");

        if (MODES != 0) begin
            if (RELEASE != 0) start_nonce = 16'hBEEF;
            describe;
        end

        // 1. credits ahead of the blocks: 60 frames (3 at a slow rate), a credit every 500 ns
        // for 30 us
        for (round = 0; round < 60; round = round + 1) begin
            credit = ~credit;
            repeat (25) @(negedge clk);
            // (at a place among the blocks that is another in each run, and with frames owed)
            if (MODES != 0 && round > 20 && round % 13 == 0) change_outputs;
        end
        wait_frames(FIRST, WAIT);
        if ((!OVER || WIDE != 0 && HELD) && fifo_lost != 0) fail("the FIFO dropped words although frames were owed");
        if ((!OVER || WIDE != 0 && HELD) && samples_said_dropped != 0) fail("a block says samples were dropped although frames were owed");
        if (PACKED == 0 && FLOOD && fifo_lost == 0) fail("a mode of 500 MB/s dropped nothing");
        if (PACKED == 0 && OVER && took < (FIRST - 1) * BLOCK_NS * 1.1) fail("a mode over the core's way came at its rate");
        // at the stock's top rates a block takes the link less time than it takes to come
        if (MEMORY != 0 && BUSY && !OVER && memory_blocks != 0) fail("a block went into the memory although the link kept up");
        fast_fill = most_fill;
        // the samples the FIRST - 1 blocks hold, by their indexes, came in the time the samples take:
        // 250 K a block that is plain and full, any number for one of runs or sent for its age
        want = 1.0 * took_samples * TIMES * NS;
        $display("part 1: %0d blocks in %0.1f us, %0.3f MS/s of %0d channels; the FIFO held %0d words at most of %0d",
                 FIRST - 1, took / 1000.0, took_samples * TIMES / took * 1000.0, CH, fast_fill, WIDE != 0 ? 1024 : 1 << FIFO_AW);
        if (!OVER && (took < want * 0.99 || took > want * 1.01))
            fail("the blocks did not come at the mode's rate");

        if (FULL != 0) begin
            full_memory;
        end else if (RECOVER != 0) begin
            // 2. nothing taken for 24 blocks' time (48 where the blocks get smaller on the way), then a credit a block's time on the link apart
            // until the memory is empty again, and 10 more
            repeat (STALL * BLOCK_NS / 20) @(negedge clk);
            if (dut.most_held < (NEEDED ? PRESSED_FROM : 16 * 64)) fail("the memory did not take up the stalled link's blocks");
            for (round = 0; round < 400 && !(round > 20 && mem_empty); round = round + 1) begin
                credit = ~credit;
                repeat (120) @(negedge clk);
            end
            if (!mem_empty) fail("the memory did not run empty after the stalled link went on");
            straight_then = straight_blocks;
            // (blocks of changes hold more than a plain one's time)
            for (round = 0; round < 10 || STALL > 24 && round < 60 && straight_blocks < straight_then + 5;
                 round = round + 1) begin
                credit = ~credit;
                repeat (BLOCK_NS / 20) @(negedge clk);
            end
            if (straight_blocks < straight_then + 5) fail("the blocks did not go past the memory again");
            if (fifo_lost != 0 || samples_said_dropped != 0)
                fail("a stalled link dropped samples although the memory had room");
            $display("the link stalled for %0.1f us: the memory held %0d of %0d blocks and ran empty again",
                     STALL * BLOCK_NS / 1000.0, dut.most_held / 64, MEMORY_BLOCKS);
            if (NEEDED && turns != 3) fail("the link did not count as keeping up, as behind and as keeping up again");
        end else if ((PATTERN != 0 || NOISE != 0) && !SLOW && !PACKS) begin
            // 2. no credits for 60 us (the buffers fill, then the FIFO), then one every 20 us
            repeat (3000) @(negedge clk);
            if (!HELD && fifo_lost == 0) fail("the FIFO did not overflow without credits");
            if (HELD && !OVER && fifo_lost != 0) fail("the FIFO dropped although the memory had room");
            if (HELD && dut.most_held == 0 && BUSY)
                fail("no block went into the memory without credits");
            for (round = 0; round < ROUNDS; round = round + 1) begin
                credit = ~credit;
                repeat (1000) @(negedge clk);
            end
            // (packed, the stream pattern packs in part: its blocks of runs may fit what the
            // memory takes in the time; only the pattern that changes at every sample must drop)
            if (fifo_lost == 0 && BUSY) fail("the FIFO did not overflow with too few credits");
            wait_frames(60 + ROUNDS, WAIT);
            // 3. credits ahead again: what waited goes, and the blocks catch up
            for (round = 0; round < 40; round = round + 1) begin
                credit = ~credit;
                repeat (25) @(negedge clk);
            end
            wait_frames(100 + ROUNDS, WAIT);
        end

        // a stop: the block in work, then the last one
        payload[0] = 32'd0;
        mcu_send(26'd2, 1);
        repeat (200) @(negedge clk);
        if (dut.core.running) fail("sampling goes on after a stop");
        // credits until the last block came (with the memory, what it still holds goes first)
        for (round = 0; round < 200 + 3 * MEMORY_BLOCKS * FULL && !ended; round = round + 1) begin
            credit = ~credit;
            repeat (100) @(negedge clk);
        end
        repeat (2000) @(negedge clk);
        if (!ended) fail("the last block did not come after the stop");
        if (MODES != 0) describe;       // the nonce of the last outputs frame, taken in the capture
        if (MEMORY != 0) begin
            $display("the memory: %0d blocks went past it, %0d through it; it held %0d words of 16 bytes at most (%0d blocks)",
                     straight_blocks, memory_blocks, dut.most_held, dut.most_held / 64);
            // (packed, a signal that packs, the inputs' walking one or the stream pattern in part,
            // makes few enough blocks that none need wait)
            if (!SLOW && BUSY && (straight_blocks == 0 || (memory_blocks == 0) == HELD))
                fail("the blocks did not take both ways");
            if (mcu_data !== {HELD, fifo_lost != 0, 4'b1010, dut.most_held})
                fail("the data lines between frames do not show the memory's high-water mark");
            if ((PATTERN != 0 || NOISE != 0) && RECOVER == 0 && !SLOW && BUSY && HELD && dut.most_held < 64 * (MEMORY_BLOCKS - 1)) fail("the memory never held nearly all it can");
        end
        $fclose(out);
        if (PATTERN == 0 && phase < 0) fail("no lane was ever high");
        if (NOISE != 0) $display("the noise: %0d sample times of %0d channels are what the inputs were", noise_checked, CH);
        if (RECOVER != 0 && fifo_lost != 0) fail("samples were dropped after the stalled link went on");
        if (fifo_overrun) fail("a word of a block that was begun found the FIFO full");
        if (samples_said_dropped != K * fifo_lost)
            fail("the samples the blocks say were dropped are not the words the FIFO dropped");
        signals_off;
        if (CHANGES != 0) $display("part of the blocks, %0d, were of changes", blocks_of_changes);
        $display("PASS: %0d blocks, %0d of them after drops; the FIFO dropped %0d words, the blocks said %0d samples dropped",
                 frames, blocks_dropped, fifo_lost, samples_said_dropped);
        $finish;
    end

    // nothing goes on for ever
    initial begin
        #(5_000_000 + 2 * FIRST * BLOCK_NS);
        if (FULL != 0) #50_000_000;
        if (TRIGGER != 0) #(20_000_000 + 40 * IN_WORD * BLOCK_NS);
        if (SWITCH != 0) #(20_000_000 + 1500 * BLOCK_NS);
        fail("the test took too long");
    end

endmodule

`default_nettype wire
