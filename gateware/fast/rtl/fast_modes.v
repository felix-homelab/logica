// SPDX-License-Identifier: Apache-2.0
//
// The fast design's modes in one build (README.md, "The modes", "The rates"): the words of a
// plain block for the mode the start asked for, on the word clock (125 MHz). One divider
// (rtl/fast_divide.v) says which sample times are kept, for all 32 inputs and every mode; here
// the lanes are chosen from its samples, laid side by side at the mode's width, and gathered into
// words, one path for all modes.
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
// reported. The divide is at least the table's (rtl/fast_design.v makes it that), so a clock's
// samples are at most 32 bits: never more than a word. Modes 6 and 7 are not asked for.
//
// Modes 4 and 5 are folded (devices/fnirsi-dla/protocol, `fpga::fast_fold`): there is no width
// under 4 lanes, so the samples of 2 channels or 1 fill the 4 lanes of a block's sample with
// consecutive sample times, the earliest lowest. They take every sample time of 1 ns whatever the
// divide says, and the stream pattern whatever the period says.
//
// Lane i is input map[i]; with 32 lanes lane i is input i, and with PATTERN = 1 bit i of the
// pattern's sample, whatever the map says.
//
// Lanes in use. A lane whose bit in `used` is 0 is 0 in every sample, whatever its input does: the
// spare lanes of a width end no run of the packer's (README.md, "The lanes in use"). `kept_samples`
// still has every input as it was.
//
// Words. A clock brings a whole number of nibbles (4 bits): the samples it keeps times the
// lanes. `fill` nibbles wait in `held`; the new ones are turned round by `fill` places, so that
// each stands where it belongs in the word, those past the word's end from its nibble 0 on.
// When the word is full it goes out, and what went past its end is held.
//
// `mode`, `divide`, `period`, `map` and `used` must not change while `active` is high (rtl/fast_design.v
// crosses them while it is low).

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
    input  wire [31:0]  used,       // bit i: lane i is in use
    output wire [3:0]   kept,       // the divider's samples of this clock, for the trigger: how many,
    output wire [255:0] kept_samples,   // and slot s, input i at 32*s + i
    output reg          word_valid = 1'b0,
    output reg  [31:0]  word = 32'd0
);

    // ---- 1. the samples kept ----
    // The folds begin with the first clock of `active`, the others with the second: as when each
    // mode had a divider of its own, so a capture's blocks are the same to the bit.
    wire folded = mode[2];
    reg  active_before = 1'b0;
    always @(posedge clk) active_before <= active;
    wire take = active && (folded || active_before);

    wire [3:0]   count;
    wire [255:0] samples;
    assign kept = count;
    assign kept_samples = samples;
    fast_divide #(.PATTERN(PATTERN)) divider (
        .clk(clk), .active(take), .divide(folded ? 24'd1 : divide),
        .period(folded ? 24'd0 : period), .times(times), .count(count), .samples(samples));

    // ---- 2. the lanes ----
    // lane i of slot s: a slot has only the lanes of the widths that keep so many samples a clock
    reg  [127:0] lanes = 128'd0;        // lane i of slot s at 16 s + i
    reg  [31:0]  all = 32'd0;           // slot 0 with 32 lanes
    reg  [31:0]  sample;
    reg  [127:0] chosen;                // `lanes` of this clock (worked out whole, for the simulator's sake)
    integer s, i;
    always @(posedge clk) begin
        chosen = 128'd0;
        for (s = 0; s < 8; s = s + 1) begin
            sample = samples[32*s +: 32];
            for (i = 0; i < 16; i = i + 1)
                if (i < (s < 2 ? 16 : s < 4 ? 8 : 4))
                    chosen[16*s + i] = PATTERN != 0 ? sample[i] : sample[map[5*i +: 5]];
        end
        lanes <= chosen;
        all <= samples[31:0];
    end

    // ---- 3. side by side at the mode's width: a clock's samples, the first lowest ----
    reg [3:0]  count_lanes = 4'd0;      // the samples in `lanes`
    reg [31:0] fresh = 32'd0;           // the bits past `nibbles` mean nothing
    reg [3:0]  nibbles = 4'd0;          // 0 to 8
    reg [31:0] used_bits = 32'd0;       // `used` for each bit of `fresh`
    always @(posedge clk)
        case (mode)
            3'd0: used_bits <= {4{used[7:0]}};
            3'd1: used_bits <= {2{used[15:0]}};
            3'd2: used_bits <= used;
            3'd3: used_bits <= {8{used[3:0]}};
            3'd4: used_bits <= {16{used[1:0]}};
            default: used_bits <= {32{used[0]}};
        endcase
    reg [31:0] beside;                  // the samples side by side, every lane
    integer n;
    always @(posedge clk) begin
        count_lanes <= count;
        beside = 32'd0;
        case (mode)
            3'd0: begin
                for (n = 0; n < 4; n = n + 1) beside[8*n +: 8] = lanes[16*n +: 8];
                nibbles <= {count_lanes[2:0], 1'b0};
            end
            3'd1: begin
                for (n = 0; n < 2; n = n + 1) beside[16*n +: 16] = lanes[16*n +: 16];
                nibbles <= {count_lanes[1:0], 2'b00};
            end
            3'd2: begin
                beside = all;
                nibbles <= {count_lanes[0], 3'b000};
            end
            3'd3: begin
                for (n = 0; n < 8; n = n + 1) beside[4*n +: 4] = lanes[16*n +: 4];
                nibbles <= count_lanes;
            end
            3'd4: begin
                for (n = 0; n < 8; n = n + 1) beside[2*n +: 2] = lanes[16*n +: 2];
                nibbles <= {1'b0, count_lanes[3:1]};
            end
            default: begin
                for (n = 0; n < 8; n = n + 1) beside[n] = lanes[16*n];
                nibbles <= {2'b00, count_lanes[3:2]};
            end
        endcase
        fresh <= beside & used_bits;
    end

    // ---- 4. the words ----
    reg  [2:0]  taken = 3'd0;           // taken[2]: `fresh` is of a clock that was taken
    reg  [31:0] held = 32'd0;           // `fill` nibbles, the first lowest; those above mean nothing
    reg  [2:0]  fill = 3'd0;
    wire [3:0]  total = {1'b0, fill} + nibbles;     // at most 15: a full word from 8 on
    wire [63:0] turned = {fresh, fresh} << {fill, 2'b00};
    reg  [31:0] joined;
    integer q;
    always @* begin
        for (q = 0; q < 8; q = q + 1)
            joined[4*q +: 4] = q < fill ? held[4*q +: 4] : turned[32 + 4*q +: 4];
    end
    always @(posedge clk) begin
        taken <= {taken[1:0], take};
        word_valid <= taken[2] && total[3];
        word <= joined;
        held <= total[3] ? turned[63:32] : joined;
        fill <= taken[2] ? total[2:0] : 3'd0;
    end

endmodule

`default_nettype wire
