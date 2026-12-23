// SPDX-License-Identifier: Apache-2.0
//
// The fast design's modes in one build (README.md, "The modes", "The rates"): the words of a
// plain block for the mode the start asked for, on the word clock (125 MHz). The four widths
// sample at any rate of 1 GS/s divided by a whole number (rtl/fast_divide.v), the two folded
// modes at 1 GS/s (rtl/fast_lanes.v). Only the one in `mode` samples, the others stay in their
// reset, and the words of the one that samples go out. The lanes are chosen once for all of
// them: the 16 the start's lane map names, and the 32 inputs as they are.
//
//   mode  lanes  rate                            a block's samples
//   0     8      1 GS/s / divide, divide >= 2   8 channels
//   1     16     1 GS/s / divide, divide >= 4   16 channels
//   2     32     1 GS/s / divide, divide >= 8   32 channels
//   3     4      1 GS/s / divide, divide >= 1   4 channels
//   4     2      1 GS/s                          4 lanes: 2 times of 2 channels
//   5     1      1 GS/s                          4 lanes: 4 times of 1 channel
//
// The top rate the design reports for each width is 250 MB/s of samples: 8 lanes at divide 4,
// 16 at 8, 32 at 16, 4 at 2. A smaller divide (8 at 500 MS/s, 16 at 250, 32 at 125 or 100,
// 4 at 1 GS/s) is more than the link and USB carry: it drops whole blocks, said, and is not
// reported.
//
// Modes 4 and 5 are folded (devices/fnirsi-dla/protocol, `fpga::fast_fold`): there is no width
// under 4 lanes, so the samples of 2 channels or 1 fill the 4 lanes of a block's sample with
// consecutive sample times, the earliest lowest, which is what fast_lanes makes of 2 lanes or 1
// at 16 or 32 samples a word.
//
// `mode` and `divide` must not change while `active` is high (rtl/fast_design.v crosses them
// while it is low, as the lane map).

`default_nettype none

module fast_modes #(
    parameter PATTERN = 0
) (
    input  wire         clk,
    input  wire         active,
    input  wire [2:0]   mode,
    input  wire [23:0]  divide,     // modes 0 to 3: base clocks of 1 ns a sample (above)
    input  wire [23:0]  period,     // with PATTERN = 1, modes 0 to 3: rtl/fast_divide.v's
    input  wire [255:0] times,      // input i at sample time t: times[8*i + t]
    input  wire [79:0]  map,        // lane i is input map[5*i +: 5]
    output reg          word_valid = 1'b0,
    output reg  [31:0]  word = 32'd0
);

    // ---- the lanes, chosen once: 16 by the map, and all 32 ----
    reg [127:0] mapped = 128'd0;
    reg [255:0] all = 256'd0;
    reg         active_here = 1'b0;
    reg [2:0]   mode_here = 3'd0;
    integer l;
    always @(posedge clk) begin
        for (l = 0; l < 16; l = l + 1)
            mapped[8*l +: 8] <= times[8*map[5*l +: 5] +: 8];
        all <= times;
        active_here <= active;
        mode_here <= mode;
    end
    wire [255:0] mapped_wide = {128'd0, mapped};

    // ---- a fast_divide for each width, a fast_lanes for each fold ----
    wire [5:0]   valid_of;
    wire [191:0] word_of;
    wire [5:0]   on;
    genvar m;
    generate
        for (m = 0; m < 6; m = m + 1) begin : modes
            assign on[m] = active_here && mode_here == m;
        end
    endgenerate

    fast_divide #(.LANES(8), .PATTERN(PATTERN)) mode0 (
        .clk(clk), .active(on[0]), .divide(divide), .period(period), .times(mapped_wide),
        .word_valid(valid_of[0]), .word(word_of[0 +: 32]));
    fast_divide #(.LANES(16), .PATTERN(PATTERN)) mode1 (
        .clk(clk), .active(on[1]), .divide(divide), .period(period), .times(mapped_wide),
        .word_valid(valid_of[1]), .word(word_of[32 +: 32]));
    fast_divide #(.LANES(32), .PATTERN(PATTERN)) mode2 (
        .clk(clk), .active(on[2]), .divide(divide), .period(period), .times(all),
        .word_valid(valid_of[2]), .word(word_of[64 +: 32]));
    fast_divide #(.LANES(4), .PATTERN(PATTERN)) mode3 (
        .clk(clk), .active(on[3]), .divide(divide), .period(period), .times(mapped_wide),
        .word_valid(valid_of[3]), .word(word_of[96 +: 32]));
    fast_lanes #(.LANES(2), .DIVIDE(1), .PATTERN(PATTERN), .SELECTED(1)) mode4 (
        .clk(clk), .active(on[4]), .times(mapped_wide), .map(80'd0),
        .word_valid(valid_of[4]), .word(word_of[128 +: 32]));
    fast_lanes #(.LANES(1), .DIVIDE(1), .PATTERN(PATTERN), .SELECTED(1)) mode5 (
        .clk(clk), .active(on[5]), .times(mapped_wide), .map(80'd0),
        .word_valid(valid_of[5]), .word(word_of[160 +: 32]));

    // ---- the words of the mode that samples ----
    always @(posedge clk) begin
        word_valid <= |valid_of;
        word <= word_of[32*(mode_here > 3'd5 ? 3'd0 : mode_here) +: 32];
    end

endmodule

`default_nettype wire
