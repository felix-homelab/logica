// SPDX-License-Identifier: Apache-2.0
//
// One width of the fast design at any rate of 1 GS/s divided by a whole number (README.md,
// "The rates"): from the lanes' sample times to the words of a plain block, on the word clock
// (125 MHz). It keeps every DIVIDE-th sample time of 1 ns, the first at time 0 of the first
// clock, and packs them as rtl/fast_lanes.v does: K = 32 / LANES samples to a word, the first in
// the lowest bits. With a power of two at or under 8 it keeps the times fast_lanes keeps
// (0, DIVIDE, 2 DIVIDE ... of every clock; with 16, time 0 of every second clock), so the top
// rates are what they were, sample for sample.
//
// A clock holds 8 sample times. `next` is the time of the next sample to keep, counted from this
// clock's time 0:
//
//   - divide under 8 ("under 8"): next is under the divide, so this clock keeps the times
//     next + j * divide for j = 0, 1 ... while they are under 8 (1 to K of them), and the next
//     clock's first is the first of them at 8 or more, less 8;
//   - divide 8 or more: this clock keeps time `next` if it is under 8, and then the next is
//     `next + divide - 8`; else none, and it is `next - 8`.
//
// The divide is at least LANES / 4 (the start asks for less, rtl/fast_design.v makes it that),
// so a clock keeps at most K samples, 32 bits: never more than a word. The divide holds while
// `active` is low and after (rtl/fast_design.v crosses it with the mode); what follows from it
// is worked out while `active` is low.
//
// Two stages: the samples this clock keeps (at most K of LANES bits, those not kept 0) and how
// many, then the words. With PATTERN = 1 the samples are the stream design's test pattern for
// the sample's index n, as in fast_lanes: n[10] ? n : {n[31:10], 10'd0}, its low LANES bits; or,
// with `period` not 0, the pattern that changes every `period` samples (`packed::period_pattern`
// in devices/fnirsi-dla/protocol): the whole periods before n, its low LANES bits. That period is
// 1 (every sample changes) or at least K (at most one change in the samples of a clock); between
// them the samples are not that pattern. The packer's bench runs choose it (README.md, "Packed").

`default_nettype none

module fast_divide #(
    parameter LANES = 8,        // 4, 8, 16 or 32
    parameter PATTERN = 0
) (
    input  wire         clk,
    input  wire         active,     // sample; low: start again at the next rise
    input  wire [23:0]  divide,     // base clocks of 1 ns a sample, at least LANES / 4
    input  wire [23:0]  period,     // with PATTERN = 1: 0 the stream pattern, else (above)
    input  wire [255:0] times,      // lane i at sample time t: times[8*i + t] (chosen already, from registers)
    output reg          word_valid = 1'b0,
    output reg  [31:0]  word = 32'd0
);

    localparam K = 32 / LANES;      // samples in a word, and the most a clock keeps

    // ---- the lanes: `times` comes from registers (rtl/fast_modes.v), and is used as it is ----
    wire [8*LANES-1:0] lane_times = times[8*LANES-1:0];
    reg                active_lanes = 1'b0;
    always @(posedge clk) active_lanes <= active;

    // ---- what follows from the divide, while not sampling ----
    reg        under_8 = 1'b0;          // the divide is under 8
    reg [23:0] beyond = 24'd0;          // divide - 8, for 8 or more
    reg [7*(K+1)-1:0] steps = {(7*(K+1)){1'b0}};  // j * divide at 7 j, for j = 0 to K, when under 8
    integer j;
    always @(posedge clk) begin
        if (!active_lanes) begin
            under_8 <= divide < 24'd8;
            beyond <= divide - 24'd8;
            for (j = 0; j <= K; j = j + 1)
                steps[7*j +: 7] <= j * divide[2:0];
        end
    end

    // ---- 1. the samples this clock keeps ----
    reg [23:0] next = 24'd0;            // the time of the next sample to keep, from time 0 here
    reg [31:0] next_n = 32'd0;          // the index of the next sample kept
    reg [31:0] periods = 32'd0;         // with a period: the whole periods before next_n
    reg [23:0] left = 24'd1;            // and the samples of the one it is in, from next_n on

    function [LANES-1:0] pattern(input [31:0] n);
        reg [31:0] value;
        begin
            value = n[10] ? n : {n[31:10], 10'd0};
            pattern = value[LANES-1:0];
        end
    endfunction

    reg [7*(K+1)-1:0] at;               // when under 8: next + j * divide at 7 j
    reg [K:0]  kept;                    // slot j keeps a sample
    reg [3:0]  count;                   // how many slots keep one
    reg [6:0]  first_beyond;            // when under 8: the first of `at` at 8 or more
    reg [31:0] fresh;                   // slot j's sample at bits LANES*j, slots not kept 0
    reg [23:0] next_after;
    reg [2:0]  time_of;
    reg [7:0]  lane_byte;               // one lane's 8 sample times
    integer s, b;
    always @* begin
        for (s = 0; s <= K; s = s + 1)
            at[7*s +: 7] = {4'd0, next[2:0]} + steps[7*s +: 7];
        kept = {(K + 1){1'b0}};
        count = 4'd0;
        first_beyond = at[7*K +: 7];
        for (s = K - 1; s >= 0; s = s - 1) begin
            if (under_8 ? at[7*s +: 7] < 7'd8 : s == 0 && next < 24'd8) begin
                kept[s] = 1'b1;
            end else begin
                first_beyond = at[7*s +: 7];
            end
        end
        for (s = 0; s < K; s = s + 1)
            if (kept[s]) count = s + 1;
        if (under_8)
            next_after = {21'd0, first_beyond[2:0]};
        else
            next_after = next < 24'd8 ? next + beyond : next - 24'd8;
        fresh = 32'd0;
        for (s = 0; s < K; s = s + 1) begin
            time_of = under_8 ? at[7*s +: 3] : next[2:0];
            if (kept[s]) begin
                if (PATTERN != 0 && period == 24'd1) begin
                    fresh[LANES*s +: LANES] = periods + s;
                end else if (PATTERN != 0 && period != 24'd0) begin
                    fresh[LANES*s +: LANES] = periods + (s >= left ? 32'd1 : 32'd0);
                end else if (PATTERN != 0) begin
                    fresh[LANES*s +: LANES] = pattern(next_n + s);
                end else begin
                    for (b = 0; b < LANES; b = b + 1) begin
                        lane_byte = lane_times[8*b +: 8];
                        fresh[LANES*s + b] = lane_byte[time_of];
                    end
                end
            end
        end
    end

    reg [31:0] fresh_kept = 32'd0;
    reg [3:0]  count_kept = 4'd0;
    always @(posedge clk) begin
        if (!active_lanes) begin
            next <= 24'd0;
            next_n <= 32'd0;
            periods <= 32'd0;
            left <= period;
            fresh_kept <= 32'd0;
            count_kept <= 4'd0;
        end else begin
            next <= next_after;
            next_n <= next_n + count;
            if (period == 24'd1) begin
                periods <= periods + count;
            end else if ({20'd0, count} >= left) begin
                periods <= periods + 32'd1;
                left <= left + period - {20'd0, count};
            end else begin
                left <= left - {20'd0, count};
            end
            fresh_kept <= fresh;
            count_kept <= count;
        end
    end

    // ---- 2. the words: what is held, and this clock's samples after it ----
    reg  [63:0] acc = 64'd0;            // `fill` samples, the first lowest; the bits above 0
    reg  [3:0]  fill = 4'd0;
    wire [63:0] joined = acc | ({32'd0, fresh_kept} << (LANES * fill));
    wire [4:0]  total = fill + count_kept;
    always @(posedge clk) begin
        word_valid <= 1'b0;
        if (!active_lanes) begin
            acc <= 64'd0;
            fill <= 4'd0;
        end else if (total >= K) begin
            word <= joined[31:0];
            word_valid <= 1'b1;
            acc <= {32'd0, joined[63:32]};
            fill <= total - K;
        end else begin
            acc <= joined;
            fill <= total[3:0];
        end
    end

endmodule

`default_nettype wire
