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
// channels) and the trigger are not read: the build fixes the rate and the lanes, and there
// is no trigger yet (issue #208, step 7). A stop ends the capture with an empty last block.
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
    parameter TICK_BITS = 25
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
    input  wire [31:0] input_a
);

    // ---- clocks ----
    wire clk_io_r1, clk_io_r2, clk_word, io_rst, word_ready;
    fast_clocks io_clocks (
        .clk_50m(clk_50m), .clk_io_r1(clk_io_r1), .clk_io_r2(clk_io_r2), .clk_word(clk_word),
        .io_rst(io_rst), .word_ready(word_ready));
    wire clk, clk_ready;
    sample_clock #(.PLL(1)) clocks (.clk_50m(clk_50m), .clk(clk), .ready(clk_ready));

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

    wire        word_valid;
    wire [31:0] word;
    fast_lanes #(.LANES(LANES), .DIVIDE(DIVIDE), .PATTERN(PATTERN)) lanes (
        .clk(clk_word), .active(active), .times(times), .map(map_word),
        .word_valid(word_valid), .word(word));

    // ---- across to the core's clock ----
    wire        fifo_valid;
    wire [32:0] fifo_data;
    wire        fifo_take;
    wire        fifo_empty;
    wire [31:0] words_lost;
    word_fifo #(.AW(FIFO_BITS)) fifo (
        .clk_w(clk_word), .w_active(active), .w_valid(word_valid), .w_data(word),
        .lost(words_lost),
        .clk_r(clk), .r_valid(fifo_valid), .r_data(fifo_data), .r_take(fifo_take),
        .r_empty(fifo_empty));

    // ---- the blocks, on the core's clock ----
    reg  [1:0] active_met = 2'b00;          // active_met[1]: the word side's `active`, seen here
    reg  [3:0] agreed = 4'd0;               // clocks the two have agreed
    always @(posedge clk) begin
        active_met <= {active_met[0], active};
        if (active_met[1] != run) agreed <= 4'd0;
        else if (agreed != 4'd8) agreed <= agreed + 4'd1;
    end
    wire words_idle = !run && !active_met[1] && agreed == 4'd8 && fifo_empty;

    wire        restart;
    wire        ending;
    wire        blk_valid, blk_end, blk_ready, blk_lost;
    wire [31:0] blk_word;
    plain_blocks #(.LANES(LANES)) blocks (
        .clk(clk), .rst(restart), .finish(ending),
        .in_valid(fifo_valid), .in_data(fifo_data), .in_take(fifo_take), .lost(blk_lost),
        .out_valid(blk_valid), .out_word(blk_word), .out_end(blk_end), .out_ready(blk_ready));

    wire [31:0] setting;
    wire        setting_given;
    stream_core #(
        .MCU_CLOCK(1),
        .HALF(0),                   // the link at 120 MHz, a word in every clock: 480 MB/s
        .IO_REGISTERS(SIM == 0),
        .TICK_BITS(TICK_BITS),
        .SETTINGS(1),
        .WORDS(1)
    ) core (
        .clk_50m(clk_50m),
        .clk_sample(clk),
        .clk_sample_ready(clk_ready),
        .from_mcu(from_mcu),
        .to_mcu(to_mcu),
        .mcu_data(mcu_data),
        .led_red_n(led_red_n),
        .led_green_n(led_green_n),
        .led_blue_n(led_blue_n),
        .sample(32'd0),
        .tick(),
        .index(),
        .setting(setting),
        .setting_given(setting_given),
        .mem_wr_valid(),
        .mem_wr_data(),
        .mem_wr_ready(1'b0),
        .mem_rd_valid(1'b0),
        .mem_rd_data(128'd0),
        .mem_rd_ready(),
        .mem_empty(1'b1),
        .mem_ok(1'b0),
        .run(run),
        .restart(restart),
        .ending(ending),
        .lane_words(lane_words),
        .lanes_given(lanes_given),
        .blk_valid(blk_valid),
        .blk_word(blk_word),
        .blk_end(blk_end),
        .blk_ready(blk_ready),
        .blk_idle(words_idle),
        .blk_lost(blk_lost)
    );

    // ---- the threshold: an 11-bit PWM and its sign, as gateware/inputs sets them ----
    reg  [10:0] pwm_count = 11'd0;
    wire [10:0] duty = setting_given ? setting[10:0] : DUTY[10:0];
    always @(posedge clk) pwm_count <= pwm_count + 11'd1;
    assign threshold_level = pwm_count < duty;
    assign threshold_sign = setting_given ? setting[11] : (SIGN != 0);

    assign pwm_out = 4'b0000;

endmodule

`default_nettype wire
