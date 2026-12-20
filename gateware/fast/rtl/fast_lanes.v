// SPDX-License-Identifier: Apache-2.0
//
// From the inputs' sample times to the words of a plain block, on the word clock (125 MHz):
//
// 1. Lanes. Lane i of a sample is input `map[i]` (5 bits a lane, lane 0 lowest; the start's
//    lane map, devices/fnirsi-dla/docs/packed-stream.md, "Which input each lane is"); with 32
//    lanes lane i is input i. Each lane takes that input's 8 sample times of the clock.
// 2. Rate. One sample time in DIVIDE is kept: with DIVIDE 8 or less, the times 0, DIVIDE,
//    2 DIVIDE ... of every clock (8 / DIVIDE samples a clock); with more, time 0 of every
//    DIVIDE / 8th clock. The rate is 1 GS/s / DIVIDE.
// 3. Words. The samples fill 32-bit words the way a plain block holds them: K = 32 / LANES
//    samples to a word, the first in the lowest bits. A word is out (`word_valid`, one clock)
//    as soon as it is full: every clock at 32 bits a clock, every second at 16 and so on.
//
// With PATTERN = 1 the samples are not the inputs but the stream design's test pattern for the
// sample's index n (gateware/stream/rtl/stream_top.v, `packed::stream_pattern` in
// devices/fnirsi-dla/protocol): n[10] ? n : {n[31:10], 10'd0}, its low LANES bits. The index
// counts the samples kept since `active` rose, those the FIFO then drops included, so the
// host can check every sample of every block.
//
// LANES and DIVIDE are fixed by the build: 8 lanes at DIVIDE 4 (250 MS/s, 250 MB/s raw) is the
// first mode. The others follow by parameter as long as at most 32 bits come in a clock
// (LANES * 8 / DIVIDE <= 32, powers of two): 16 at 8 (125 MS/s), 4 at 2 (500 MS/s), 4 at 1
// (1 GS/s, a word a clock) and the doubled modes of issue #208 (8 at 2, 16 at 4, 32 at 8).
// Nothing here is in the 100 MHz core's way: the words cross to it through rtl/word_fifo.v.

`default_nettype none

module fast_lanes #(
    parameter LANES = 8,        // 4, 8, 16 or 32; 2 and 1 for the folded modes (fast_modes.v)
    parameter DIVIDE = 4,       // a power of two; LANES * 8 / DIVIDE <= 32
    parameter PATTERN = 0,
    // 1: `times` holds the lanes already, lane i at times[8*i +: 8], and `map` is not read
    // (rtl/fast_modes.v chooses them once for all its modes)
    parameter SELECTED = 0
) (
    input  wire         clk,
    input  wire         active,     // sample; low: start again at the next rise
    input  wire [255:0] times,      // input i at sample time t: times[8*i + t]
    input  wire [79:0]  map,        // lane i is input map[5*i +: 5]; with 32 lanes unused
    output reg          word_valid = 1'b0,
    output reg  [31:0]  word = 32'd0
);

    localparam S = DIVIDE <= 8 ? 8 / DIVIDE : 1;        // samples kept in a clock that keeps
    localparam SKIP = DIVIDE <= 8 ? 1 : DIVIDE / 8;     // clocks from one that keeps to the next
    localparam B = S * LANES;                           // bits kept in such a clock
    localparam K = 32 / LANES;                          // samples in a word
    localparam FILLS = K / S;                           // clocks that keep, to a word

    // ---- 1. lanes, registered ----
    reg [8*LANES-1:0] lane_times = {(8*LANES){1'b0}};
    reg               active_lanes = 1'b0;
    integer l;
    always @(posedge clk) begin
        for (l = 0; l < LANES; l = l + 1)
            lane_times[8*l +: 8] <= LANES == 32 || SELECTED != 0 ? times[8*l +: 8]
                                                                 : times[8*map[5*l +: 5] +: 8];
        active_lanes <= active;
    end

    // ---- 2. the samples kept in this clock, sample 0 lowest ----
    reg [31:0] next_n = 32'd0;      // the index of the next sample kept
    reg [15:0] phase = 16'd0;       // clocks since one that kept, with DIVIDE above 8

    function [LANES-1:0] pattern(input [31:0] n);
        reg [31:0] value;
        begin
            value = n[10] ? n : {n[31:10], 10'd0};
            pattern = value[LANES-1:0];
        end
    endfunction

    reg [B-1:0] fresh;
    integer s, b;
    always @* begin
        for (s = 0; s < S; s = s + 1) begin
            if (PATTERN != 0) begin
                fresh[LANES*s +: LANES] = pattern(next_n + s);
            end else begin
                for (b = 0; b < LANES; b = b + 1)
                    fresh[LANES*s + b] = lane_times[8*b + s*(DIVIDE <= 8 ? DIVIDE : 0)];
            end
        end
    end

    wire keep = active_lanes && phase == 16'd0;

    // ---- 3. the words ----
    reg [31:0] acc = 32'd0;
    reg [7:0]  fills = 8'd0;
    wire [31:0] joined;
    generate
        if (B == 32) begin : whole
            assign joined = fresh;
        end else begin : part
            assign joined = {fresh, acc[31:B]};
        end
    endgenerate

    always @(posedge clk) begin
        word_valid <= 1'b0;
        if (!active_lanes) begin
            next_n <= 32'd0;
            phase <= 16'd0;
            fills <= 8'd0;
            acc <= 32'd0;
        end else begin
            phase <= phase == SKIP - 1 ? 16'd0 : phase + 16'd1;
            if (keep) begin
                next_n <= next_n + S;
                acc <= joined;
                if (fills == FILLS - 1) begin
                    fills <= 8'd0;
                    word <= joined;
                    word_valid <= 1'b1;
                end else begin
                    fills <= fills + 8'd1;
                end
            end
        end
    end

endmodule

`default_nettype wire
