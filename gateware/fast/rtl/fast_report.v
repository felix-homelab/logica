// SPDX-License-Identifier: Apache-2.0
//
// The fast design's report (devices/fnirsi-dla/protocol, design::fast), written by
// `cargo run -p logica-fnirsi-dla-protocol --example design_report verilog`: do not edit.
// Constants for stream_core.v (REPORT = 1), which sends them in answer to a describe frame:
// two reports, the memory calibrated or not, which differ in the memory's flags and the
// checksum; word 0 in the lowest bits. `last` is the index of the checksum.

`default_nettype none

module fast_report #(
    parameter PATTERN = 0           // 1: the build that sends the test pattern
) (
    output wire [32*64-1:0] uncalibrated,
    output wire [32*64-1:0] calibrated,
    output wire [5:0]       last
);
    localparam INPUTS_WORDS = 29;
    localparam [32*29-1:0] INPUTS_UNCAL = {
        32'h7e0b4ad6, 32'h00000001, 32'h00000006, 32'h00000001,
        32'h000c0003, 32'h00000200, 32'h00000001, 32'h00070002,
        32'h00000120, 32'h00050001, 32'h00080920, 32'h00040910,
        32'h00020908, 32'h00010904, 32'h00080004, 32'h00100020,
        32'h00080010, 32'h00040008, 32'h00020404, 32'h00040004,
        32'h000003e8, 32'h3b9aca00, 32'h00030002, 32'h00000600,
        32'h00020001, 32'h74736166, 32'h00010001, 32'h0000001a,
        32'h44520100
    };
    localparam [32*29-1:0] INPUTS_CAL = {
        32'ha73086d9, 32'h00000001, 32'h00000006, 32'h00000001,
        32'h000c0003, 32'h00000200, 32'h00000003, 32'h00070002,
        32'h00000120, 32'h00050001, 32'h00080920, 32'h00040910,
        32'h00020908, 32'h00010904, 32'h00080004, 32'h00100020,
        32'h00080010, 32'h00040008, 32'h00020404, 32'h00040004,
        32'h000003e8, 32'h3b9aca00, 32'h00030002, 32'h00000600,
        32'h00020001, 32'h74736166, 32'h00010001, 32'h0000001a,
        32'h44520100
    };
    localparam PATTERN_WORDS = 31;
    localparam [32*31-1:0] PATTERN_UNCAL = {
        32'ha533c3ac, 32'h00000001, 32'h00000006, 32'h00000001,
        32'h000c0003, 32'h00000200, 32'h00000001, 32'h00070002,
        32'h00000120, 32'h00050001, 32'h00080920, 32'h00040910,
        32'h00020908, 32'h00010904, 32'h00080004, 32'h00100020,
        32'h00080010, 32'h00040008, 32'h00020404, 32'h00040004,
        32'h000003e8, 32'h3b9aca00, 32'h00030002, 32'h00000600,
        32'h00020001, 32'h6e726574, 32'h74617020, 32'h74736166,
        32'h00010003, 32'h0000001c, 32'h44520100
    };
    localparam [32*31-1:0] PATTERN_CAL = {
        32'h7c080fa3, 32'h00000001, 32'h00000006, 32'h00000001,
        32'h000c0003, 32'h00000200, 32'h00000003, 32'h00070002,
        32'h00000120, 32'h00050001, 32'h00080920, 32'h00040910,
        32'h00020908, 32'h00010904, 32'h00080004, 32'h00100020,
        32'h00080010, 32'h00040008, 32'h00020404, 32'h00040004,
        32'h000003e8, 32'h3b9aca00, 32'h00030002, 32'h00000600,
        32'h00020001, 32'h6e726574, 32'h74617020, 32'h74736166,
        32'h00010003, 32'h0000001c, 32'h44520100
    };
    localparam WORDS = PATTERN != 0 ? PATTERN_WORDS : INPUTS_WORDS;
    localparam [32*64-1:0] UNCAL = PATTERN != 0 ? PATTERN_UNCAL : INPUTS_UNCAL;
    localparam [32*64-1:0] CAL = PATTERN != 0 ? PATTERN_CAL : INPUTS_CAL;
    assign last = WORDS - 1;
    assign uncalibrated = UNCAL;
    assign calibrated = CAL;
endmodule

`default_nettype wire
