// SPDX-License-Identifier: Apache-2.0
//
// The fast design's modes in one build (README.md, "The modes"): the words of a plain block
// for the mode the start asked for, on the word clock (125 MHz). Every mode is a
// rtl/fast_lanes.v of its own, fixed by parameter; only the one in `mode` samples, the others
// stay in their reset, and the words of the one that samples go out. The lanes are chosen
// once for all of them: the 16 the start's lane map names, and the 32 inputs as they are.
//
//   mode  lanes  rate       a block's samples              raw
//   0     8      250 MS/s   8 channels                     250 MB/s
//   1     16     125 MS/s   16 channels                    250 MB/s
//   2     32     62.5 MS/s  32 channels                    250 MB/s
//   3     4      500 MS/s   4 channels                     250 MB/s
//   4     2      1 GS/s     4 lanes: 2 times of 2 channels 250 MB/s
//   5     1      1 GS/s     4 lanes: 4 times of 1 channel  125 MB/s
//   6     4      1 GS/s     4 channels                     500 MB/s
//   7     32     125 MS/s   32 channels                    500 MB/s
//
// Modes 4 and 5 are folded (devices/fnirsi-dla/protocol, `fpga::fast_fold`): there is no width
// under 4 lanes, so the samples of 2 channels or 1 fill the 4 lanes of a block's sample with
// consecutive sample times, the earliest lowest, which is what fast_lanes makes of 2 lanes or 1
// at 16 or 32 samples a word. Modes 6 and 7 are more than the link and USB carry: they drop
// whole blocks, said, from the start, and are here to show it.
//
// `mode` must not change while `active` is high (rtl/fast_design.v crosses it while it is low,
// as the lane map).

`default_nettype none

module fast_modes #(
    parameter PATTERN = 0
) (
    input  wire         clk,
    input  wire         active,
    input  wire [2:0]   mode,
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

    // ---- one fast_lanes for each mode ----
    wire [7:0]   valid_of;
    wire [255:0] word_of;
    wire [7:0]   on;
    genvar m;
    generate
        for (m = 0; m < 8; m = m + 1) begin : modes
            assign on[m] = active_here && mode_here == m;
        end
    endgenerate

    fast_lanes #(.LANES(8), .DIVIDE(4), .PATTERN(PATTERN), .SELECTED(1)) mode0 (
        .clk(clk), .active(on[0]), .times(mapped_wide), .map(80'd0),
        .word_valid(valid_of[0]), .word(word_of[0 +: 32]));
    fast_lanes #(.LANES(16), .DIVIDE(8), .PATTERN(PATTERN), .SELECTED(1)) mode1 (
        .clk(clk), .active(on[1]), .times(mapped_wide), .map(80'd0),
        .word_valid(valid_of[1]), .word(word_of[32 +: 32]));
    fast_lanes #(.LANES(32), .DIVIDE(16), .PATTERN(PATTERN), .SELECTED(1)) mode2 (
        .clk(clk), .active(on[2]), .times(all), .map(80'd0),
        .word_valid(valid_of[2]), .word(word_of[64 +: 32]));
    fast_lanes #(.LANES(4), .DIVIDE(2), .PATTERN(PATTERN), .SELECTED(1)) mode3 (
        .clk(clk), .active(on[3]), .times(mapped_wide), .map(80'd0),
        .word_valid(valid_of[3]), .word(word_of[96 +: 32]));
    fast_lanes #(.LANES(2), .DIVIDE(1), .PATTERN(PATTERN), .SELECTED(1)) mode4 (
        .clk(clk), .active(on[4]), .times(mapped_wide), .map(80'd0),
        .word_valid(valid_of[4]), .word(word_of[128 +: 32]));
    fast_lanes #(.LANES(1), .DIVIDE(1), .PATTERN(PATTERN), .SELECTED(1)) mode5 (
        .clk(clk), .active(on[5]), .times(mapped_wide), .map(80'd0),
        .word_valid(valid_of[5]), .word(word_of[160 +: 32]));
    fast_lanes #(.LANES(4), .DIVIDE(1), .PATTERN(PATTERN), .SELECTED(1)) mode6 (
        .clk(clk), .active(on[6]), .times(mapped_wide), .map(80'd0),
        .word_valid(valid_of[6]), .word(word_of[192 +: 32]));
    fast_lanes #(.LANES(32), .DIVIDE(8), .PATTERN(PATTERN), .SELECTED(1)) mode7 (
        .clk(clk), .active(on[7]), .times(all), .map(80'd0),
        .word_valid(valid_of[7]), .word(word_of[224 +: 32]));

    // ---- the words of the mode that samples ----
    always @(posedge clk) begin
        word_valid <= |valid_of;
        word <= word_of[32*mode_here +: 32];
    end

endmodule

`default_nettype wire
