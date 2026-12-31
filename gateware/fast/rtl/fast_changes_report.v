// SPDX-License-Identifier: Apache-2.0
//
// The report of the builds with blocks of changes (devices/fnirsi-dla/protocol,
// design::fast_changes; issue #250), written by
// `cargo run -p logica-fnirsi-dla-protocol --example design_report verilog changes`: do not
// edit. As fast_release_report.v but for the name, the blocks it sends (tag 15), by which Logica
// knows how to read it, and the interface (tag 14), by which an older one refuses it.
// Constants for stream_core.v (REPORT = 1), which sends them in answer to a describe frame:
// two reports, the memory calibrated or not, which differ in the memory's flags and the
// checksum; word 0 in the lowest bits. `last` is the index of the checksum.

`default_nettype none

module fast_changes_report #(
    parameter PATTERN = 0           // 1: the build that sends the test pattern
) (
    output wire [32*64-1:0] uncalibrated,
    output wire [32*64-1:0] calibrated,
    output wire [5:0]       last
);
    localparam INPUTS_WORDS = 43;
    localparam [32*43-1:0] INPUTS_UNCAL = {
        32'hc05ec355, 32'h00007fff, 32'h000d0001, 32'h000000fa,
        32'h00100001, 32'h00000002, 32'h000e0001, 32'h00000001,
        32'h000f0001, 32'h00000001, 32'h00000006, 32'h00000001,
        32'h000c0003, 32'h0fffffff, 32'h00001388, 32'h00000004,
        32'h000b0003, 32'h000000fa, 32'h0003ff10, 32'h00090002,
        32'h00000200, 32'h00000001, 32'h00070002, 32'h00000120,
        32'h00050001, 32'h00140020, 32'h00080010, 32'h00040008,
        32'h00020404, 32'h00040004, 32'h000003e8, 32'h3b9aca00,
        32'h00030002, 32'h00000900, 32'h00020001, 32'h00000074,
        32'h73657420, 32'h7365676e, 32'h61686320, 32'h74736166,
        32'h00010005, 32'h00000028, 32'h44520100
    };
    localparam [32*43-1:0] INPUTS_CAL = {
        32'h745982cb, 32'h00007fff, 32'h000d0001, 32'h000000fa,
        32'h00100001, 32'h00000002, 32'h000e0001, 32'h00000001,
        32'h000f0001, 32'h00000001, 32'h00000006, 32'h00000001,
        32'h000c0003, 32'h0fffffff, 32'h00001388, 32'h00000004,
        32'h000b0003, 32'h000000fa, 32'h0003ff10, 32'h00090002,
        32'h00000200, 32'h00000003, 32'h00070002, 32'h00000120,
        32'h00050001, 32'h00140020, 32'h00080010, 32'h00040008,
        32'h00020404, 32'h00040004, 32'h000003e8, 32'h3b9aca00,
        32'h00030002, 32'h00000900, 32'h00020001, 32'h00000074,
        32'h73657420, 32'h7365676e, 32'h61686320, 32'h74736166,
        32'h00010005, 32'h00000028, 32'h44520100
    };
    localparam PATTERN_WORDS = 43;
    localparam [32*43-1:0] PATTERN_UNCAL = {
        32'hdd80c14a, 32'h00007fff, 32'h000d0001, 32'h000000fa,
        32'h00100001, 32'h00000002, 32'h000e0001, 32'h00000001,
        32'h000f0001, 32'h00000001, 32'h00000006, 32'h00000001,
        32'h000c0003, 32'h0fffffff, 32'h00001388, 32'h00000004,
        32'h000b0003, 32'h000000fa, 32'h0003ff10, 32'h00090002,
        32'h00000200, 32'h00000001, 32'h00070002, 32'h00000120,
        32'h00050001, 32'h00140020, 32'h00080010, 32'h00040008,
        32'h00020404, 32'h00040004, 32'h000003e8, 32'h3b9aca00,
        32'h00030002, 32'h00000900, 32'h00020001, 32'h6e726574,
        32'h74617020, 32'h7365676e, 32'h61686320, 32'h74736166,
        32'h00010005, 32'h00000028, 32'h44520100
    };
    localparam [32*43-1:0] PATTERN_CAL = {
        32'h698780d4, 32'h00007fff, 32'h000d0001, 32'h000000fa,
        32'h00100001, 32'h00000002, 32'h000e0001, 32'h00000001,
        32'h000f0001, 32'h00000001, 32'h00000006, 32'h00000001,
        32'h000c0003, 32'h0fffffff, 32'h00001388, 32'h00000004,
        32'h000b0003, 32'h000000fa, 32'h0003ff10, 32'h00090002,
        32'h00000200, 32'h00000003, 32'h00070002, 32'h00000120,
        32'h00050001, 32'h00140020, 32'h00080010, 32'h00040008,
        32'h00020404, 32'h00040004, 32'h000003e8, 32'h3b9aca00,
        32'h00030002, 32'h00000900, 32'h00020001, 32'h6e726574,
        32'h74617020, 32'h7365676e, 32'h61686320, 32'h74736166,
        32'h00010005, 32'h00000028, 32'h44520100
    };
    localparam WORDS = PATTERN != 0 ? PATTERN_WORDS : INPUTS_WORDS;
    localparam [32*64-1:0] UNCAL = PATTERN != 0 ? PATTERN_UNCAL : INPUTS_UNCAL;
    localparam [32*64-1:0] CAL = PATTERN != 0 ? PATTERN_CAL : INPUTS_CAL;
    assign last = WORDS - 1;
    assign uncalibrated = UNCAL;
    assign calibrated = CAL;
endmodule

`default_nettype wire
