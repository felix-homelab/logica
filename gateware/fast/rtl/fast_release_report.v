// SPDX-License-Identifier: Apache-2.0
//
// The release builds' report (devices/fnirsi-dla/protocol, design::fast_release), written by
// `cargo run -p logica-fnirsi-dla-protocol --example design_report verilog release`: do not
// edit. What the first release offers (gateware/fast/README.md, "The release build"): as fast_report.v
// but for the name, the version, the trigger (tag 9), the outputs (tag 11), the model (tag 16), 32 lanes at
// divide 20 (50 MS/s) at the least, no rates that pack (tag 8) and the stock analyser's rates
// (tag 13). This is the only place that holds the release to those rates: the design takes
// every rate it can (rtl/fast_modes.v).
// Constants for stream_core.v (REPORT = 1), which sends them in answer to a describe frame:
// two reports, the memory calibrated or not, which differ in the memory's flags and the
// checksum; word 0 in the lowest bits. `last` is the index of the checksum.

`default_nettype none

module fast_release_report #(
    parameter PATTERN = 0           // 1: the build that sends the test pattern
) (
    output wire [32*64-1:0] uncalibrated,
    output wire [32*64-1:0] calibrated,
    output wire [5:0]       last
);
    localparam INPUTS_WORDS = 37;
    localparam [32*37-1:0] INPUTS_UNCAL = {
        32'hbaab0e6c, 32'h00007fff, 32'h000d0001, 32'h000000fa,
        32'h00100001, 32'h00000001, 32'h00000006, 32'h00000001,
        32'h000c0003, 32'h0fffffff, 32'h00001388, 32'h00000004,
        32'h000b0003, 32'h000000fa, 32'h0003ff10, 32'h00090002,
        32'h00000200, 32'h00000001, 32'h00070002, 32'h00000120,
        32'h00050001, 32'h00140020, 32'h00080010, 32'h00040008,
        32'h00020404, 32'h00040004, 32'h000003e8, 32'h3b9aca00,
        32'h00030002, 32'h00000900, 32'h00020001, 32'h65736165,
        32'h6c657220, 32'h74736166, 32'h00010003, 32'h00000022,
        32'h44520100
    };
    localparam [32*37-1:0] INPUTS_CAL = {
        32'h70d03e28, 32'h00007fff, 32'h000d0001, 32'h000000fa,
        32'h00100001, 32'h00000001, 32'h00000006, 32'h00000001,
        32'h000c0003, 32'h0fffffff, 32'h00001388, 32'h00000004,
        32'h000b0003, 32'h000000fa, 32'h0003ff10, 32'h00090002,
        32'h00000200, 32'h00000003, 32'h00070002, 32'h00000120,
        32'h00050001, 32'h00140020, 32'h00080010, 32'h00040008,
        32'h00020404, 32'h00040004, 32'h000003e8, 32'h3b9aca00,
        32'h00030002, 32'h00000900, 32'h00020001, 32'h65736165,
        32'h6c657220, 32'h74736166, 32'h00010003, 32'h00000022,
        32'h44520100
    };
    localparam PATTERN_WORDS = 39;
    localparam [32*39-1:0] PATTERN_UNCAL = {
        32'h9beb62eb, 32'h00007fff, 32'h000d0001, 32'h000000fa,
        32'h00100001, 32'h00000001, 32'h00000006, 32'h00000001,
        32'h000c0003, 32'h0fffffff, 32'h00001388, 32'h00000004,
        32'h000b0003, 32'h000000fa, 32'h0003ff10, 32'h00090002,
        32'h00000200, 32'h00000001, 32'h00070002, 32'h00000120,
        32'h00050001, 32'h00140020, 32'h00080010, 32'h00040008,
        32'h00020404, 32'h00040004, 32'h000003e8, 32'h3b9aca00,
        32'h00030002, 32'h00000900, 32'h00020001, 32'h6e726574,
        32'h74617020, 32'h65736165, 32'h6c657220, 32'h74736166,
        32'h00010005, 32'h00000024, 32'h44520100
    };
    localparam [32*39-1:0] PATTERN_CAL = {
        32'h519052af, 32'h00007fff, 32'h000d0001, 32'h000000fa,
        32'h00100001, 32'h00000001, 32'h00000006, 32'h00000001,
        32'h000c0003, 32'h0fffffff, 32'h00001388, 32'h00000004,
        32'h000b0003, 32'h000000fa, 32'h0003ff10, 32'h00090002,
        32'h00000200, 32'h00000003, 32'h00070002, 32'h00000120,
        32'h00050001, 32'h00140020, 32'h00080010, 32'h00040008,
        32'h00020404, 32'h00040004, 32'h000003e8, 32'h3b9aca00,
        32'h00030002, 32'h00000900, 32'h00020001, 32'h6e726574,
        32'h74617020, 32'h65736165, 32'h6c657220, 32'h74736166,
        32'h00010005, 32'h00000024, 32'h44520100
    };
    localparam WORDS = PATTERN != 0 ? PATTERN_WORDS : INPUTS_WORDS;
    localparam [32*64-1:0] UNCAL = PATTERN != 0 ? PATTERN_UNCAL : INPUTS_UNCAL;
    localparam [32*64-1:0] CAL = PATTERN != 0 ? PATTERN_CAL : INPUTS_CAL;
    assign last = WORDS - 1;
    assign uncalibrated = UNCAL;
    assign calibrated = CAL;
endmodule

`default_nettype wire
