// SPDX-License-Identifier: Apache-2.0
//
// The one divider of the fast design (README.md, "The rates"): which sample times are kept, for
// every width and for all 32 inputs at once, on the word clock (125 MHz). It keeps every
// DIVIDE-th sample time of 1 ns, the first at time 0 of the first clock, and hands on up to 8
// samples a clock, the first in slot 0, each of all 32 inputs. rtl/fast_modes.v makes the words of
// them; whatever else looks at the samples takes them from here too, so that no two parts can
// disagree about which samples exist (issue #241).
//
// A clock holds 8 sample times. `next` is the time of the next sample to keep, counted from this
// clock's time 0:
//
//   - divide under 8 ("under 8"): next is under the divide, so this clock keeps the times
//     next + s * divide for slots s = 0, 1 ... while they are under 8, and the next clock's first
//     is the first of them at 8 or more, less 8;
//   - divide 8 or more: this clock keeps time `next` if it is under 8, in slot 0, and then the
//     next is `next + divide - 8`; else none, and it is `next - 8`.
//
// A slot past the first can only hold a few of the 8 times, so its choice is that small: slot 1
// time next + divide, slot 2 time 2, 4, 6 or 7 (divide 1, 2, 3), slot 3 time 3 or 6 (divide 1, 2),
// slots 4 to 7 their own time (divide 1). A slot at `count` or above holds no sample, and what it
// shows means nothing.
//
// The divide and the period hold while `active` is high; what follows from them is worked out
// while it is low.
//
// With PATTERN = 1 the samples are the stream design's test pattern for the sample's index n, as
// in fast_lanes: n[10] ? n : {n[31:10], 10'd0}; or, with `period` not 0, the pattern that changes
// every `period` samples (`packed::period_pattern` in devices/fnirsi-dla/protocol): the whole
// periods before n. That period is 1 (every sample changes) or at least the most samples the
// divide keeps in a clock (at most one change in a clock); between them the samples are not that
// pattern. The packer's bench runs choose it (README.md, "Packed").

`default_nettype none

module fast_divide #(
    parameter PATTERN = 0
) (
    input  wire         clk,
    input  wire         active,     // take the sample times of this clock; low: start again at the next rise
    input  wire [23:0]  divide,     // base clocks of 1 ns a sample, at least 1
    input  wire [23:0]  period,     // with PATTERN = 1: 0 the stream pattern, else (above)
    input  wire [255:0] times,      // input i at sample time t: times[8*i + t]
    output reg  [3:0]   count = 4'd0,       // the samples kept in the clock before, 0 to 8
    output reg  [255:0] samples = 256'd0    // slot s, input i: samples[32*s + i]
);

    // ---- what follows from the divide, while not sampling ----
    reg        under_8 = 1'b0;          // the divide is under 8
    reg [2:0]  step = 3'd0;             // the divide, when under 8
    reg [23:0] beyond = 24'd0;          // divide - 8, for 8 or more
    always @(posedge clk) begin
        if (!active) begin
            under_8 <= divide < 24'd8;
            step <= divide[2:0];
            beyond <= divide - 24'd8;
        end
    end

    // ---- how many samples this clock keeps, and where the next clock's first is ----
    reg  [23:0] next = 24'd0;           // the time of the next sample to keep, from time 0 here
    wire [3:0]  second = {1'b0, next[2:0]} + {1'b0, step};      // slot 1's time, when under 8
    reg  [3:0]  kept;
    reg  [2:0]  first_beyond;           // when under 8: next + kept * step, less 8
    always @* begin
        case (step)
            3'd1:    kept = 4'd8;
            3'd2:    kept = 4'd4;
            3'd3:    kept = next[1] ? 4'd2 : 4'd3;
            default: kept = second[3] ? 4'd1 : 4'd2;
        endcase
        case (step)
            3'd1, 3'd2, 3'd4: first_beyond = 3'd0;
            3'd3:    first_beyond = next[1] ? 3'd0 : next[2:0] + 3'd1;
            default: first_beyond = second[3] ? second[2:0] : second[2:0] + step;
        endcase
        if (!under_8) kept = next < 24'd8 ? 4'd1 : 4'd0;
    end

    always @(posedge clk) begin
        if (!active) begin
            next <= 24'd0;
            count <= 4'd0;
        end else begin
            if (under_8) next <= {21'd0, first_beyond};
            else next <= next < 24'd8 ? next + beyond : next - 24'd8;
            count <= kept;
        end
    end

    // ---- the samples ----
    generate
        if (PATTERN != 0) begin : made
            reg [31:0] next_n = 32'd0;      // the index of the next sample kept
            reg [31:0] periods = 32'd0;     // with a period: the whole periods before next_n
            reg [23:0] left = 24'd1;        // and the samples of the one it is in, from next_n on
            function [31:0] pattern(input [31:0] n);
                pattern = n[10] ? n : {n[31:10], 10'd0};
            endfunction
            integer s;
            always @(posedge clk) begin
                for (s = 0; s < 8; s = s + 1) begin
                    if (period == 24'd1)
                        samples[32*s +: 32] <= periods + s;
                    else if (period != 24'd0)
                        samples[32*s +: 32] <= periods + (s >= left ? 32'd1 : 32'd0);
                    else
                        samples[32*s +: 32] <= pattern(next_n + s);
                end
                if (!active) begin
                    next_n <= 32'd0;
                    periods <= 32'd0;
                    left <= period;
                end else begin
                    next_n <= next_n + kept;
                    if (period == 24'd1) begin
                        periods <= periods + kept;
                    end else if ({20'd0, kept} >= left) begin
                        periods <= periods + 32'd1;
                        left <= left + period - {20'd0, kept};
                    end else begin
                        left <= left - {20'd0, kept};
                    end
                end
            end
        end else begin : taken
            wire [2:0] third = step[1:0] == 2'd1 ? 3'd2 : step[1:0] == 2'd2 ? 3'd4 : {2'b11, next[0]};
            integer i;
            reg [7:0]   of;                 // one input's 8 sample times
            reg [255:0] chosen;             // `samples` of this clock (worked out whole, for the simulator's sake)
            always @(posedge clk) begin
                for (i = 0; i < 32; i = i + 1) begin
                    of = times[8*i +: 8];
                    chosen[i] = of[next[2:0]];
                    chosen[32 + i] = of[second[2:0]];
                    chosen[64 + i] = of[third];
                    chosen[96 + i] = step[0] ? of[3] : of[6];
                    chosen[128 + i] = of[4];
                    chosen[160 + i] = of[5];
                    chosen[192 + i] = of[6];
                    chosen[224 + i] = of[7];
                end
                samples <= chosen;
            end
        end
    endgenerate

endmodule

`default_nettype wire
