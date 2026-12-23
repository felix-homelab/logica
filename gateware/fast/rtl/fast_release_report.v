// SPDX-License-Identifier: Apache-2.0
//
// The release builds' report (README.md, "The release build"; the layout is
// devices/fnirsi-dla/docs/packed-stream.md): what the first release offers, the stock analyser's
// stream rates. As fast_report.v but for the name ("fast release", "fast release pattern"), the
// version 0.4.0, 32 lanes at divide 20 (50 MS/s) at the least instead of 16, no faster rates
// for a signal that packs (tag 8; the release packs too, but offers only rates that are gap-free
// for any signal), and the rates offered (tag 13): a bit for each entry of the stock's rate table, 0
// (1 MS/s) to 14 (1 GS/s). This is the only place that holds the release to those rates: the
// design takes every rate it can (rtl/fast_modes.v).
//
// The words are not written by the protocol crate yet, as fast_report.v's are: it has no such
// report and does not know tag 13 (issue #241, R1). Until `design_report` writes this file,
// sim/fast_tb.v (RELEASE = 1) reads every field of it as the design sends it, checksum included.
//
// Constants for stream_core.v (REPORT = 1): two reports, the memory calibrated or not, which
// differ in the memory's flags and the checksum; word 0 in the lowest bits. `last` is the index
// of the checksum.

`default_nettype none

module fast_release_report #(
    parameter PATTERN = 0           // 1: the build that sends the test pattern
) (
    output wire [32*64-1:0] uncalibrated,
    output wire [32*64-1:0] calibrated,
    output wire [5:0]       last
);
    localparam INPUTS_WORDS = 24;
    localparam [32*24-1:0] INPUTS_UNCAL = {
        32'hf30a6679, 32'h00007fff, 32'h000d0001, 32'h00000200,
        32'h00000001, 32'h00070002, 32'h00000120, 32'h00050001,
        32'h00140020, 32'h00080010, 32'h00040008, 32'h00020404,
        32'h00040004, 32'h000003e8, 32'h3b9aca00, 32'h00030002,
        32'h00000400, 32'h00020001, 32'h65736165, 32'h6c657220,
        32'h74736166, 32'h00010003, 32'h00000015, 32'h44520100
    };
    localparam [32*24-1:0] INPUTS_CAL = {
        32'h74aa431a, 32'h00007fff, 32'h000d0001, 32'h00000200,
        32'h00000003, 32'h00070002, 32'h00000120, 32'h00050001,
        32'h00140020, 32'h00080010, 32'h00040008, 32'h00020404,
        32'h00040004, 32'h000003e8, 32'h3b9aca00, 32'h00030002,
        32'h00000400, 32'h00020001, 32'h65736165, 32'h6c657220,
        32'h74736166, 32'h00010003, 32'h00000015, 32'h44520100
    };
    localparam PATTERN_WORDS = 26;
    localparam [32*26-1:0] PATTERN_UNCAL = {
        32'hfb762eca, 32'h00007fff, 32'h000d0001, 32'h00000200,
        32'h00000001, 32'h00070002, 32'h00000120, 32'h00050001,
        32'h00140020, 32'h00080010, 32'h00040008, 32'h00020404,
        32'h00040004, 32'h000003e8, 32'h3b9aca00, 32'h00030002,
        32'h00000400, 32'h00020001, 32'h6e726574, 32'h74617020,
        32'h65736165, 32'h6c657220, 32'h74736166, 32'h00010005,
        32'h00000017, 32'h44520100
    };
    localparam [32*26-1:0] PATTERN_CAL = {
        32'h7cd60ba9, 32'h00007fff, 32'h000d0001, 32'h00000200,
        32'h00000003, 32'h00070002, 32'h00000120, 32'h00050001,
        32'h00140020, 32'h00080010, 32'h00040008, 32'h00020404,
        32'h00040004, 32'h000003e8, 32'h3b9aca00, 32'h00030002,
        32'h00000400, 32'h00020001, 32'h6e726574, 32'h74617020,
        32'h65736165, 32'h6c657220, 32'h74736166, 32'h00010005,
        32'h00000017, 32'h44520100
    };
    localparam WORDS = PATTERN != 0 ? PATTERN_WORDS : INPUTS_WORDS;
    localparam [32*64-1:0] UNCAL = PATTERN != 0 ? PATTERN_UNCAL : INPUTS_UNCAL;
    localparam [32*64-1:0] CAL = PATTERN != 0 ? PATTERN_CAL : INPUTS_CAL;
    assign last = WORDS - 1;
    assign uncalibrated = UNCAL;
    assign calibrated = CAL;
endmodule

`default_nettype wire
