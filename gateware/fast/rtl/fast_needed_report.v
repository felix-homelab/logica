// SPDX-License-Identifier: Apache-2.0
//
// The report of the builds that send blocks of changes when needed (devices/fnirsi-dla/protocol,
// design::fast_needed; issue #250), written by
// `cargo run -p logica-fnirsi-dla-protocol --example design_report verilog needed`: do not
// edit. As fast_changes_report.v but for the name, the version and the faster rates that are
// gap-free only while the signal packs (tag 8).
// Constants for stream_core.v (REPORT = 1), which sends them in answer to a describe frame:
// two reports, the memory calibrated or not, which differ in the memory's flags and the
// checksum; word 0 in the lowest bits. `last` is the index of the checksum.

`default_nettype none

module fast_needed_report #(
    parameter PATTERN = 0           // 1: the build that sends the test pattern
) (
    output wire [32*64-1:0] uncalibrated,
    output wire [32*64-1:0] calibrated,
    output wire [5:0]       last
);
    localparam INPUTS_WORDS = 46;
    localparam [32*46-1:0] INPUTS_UNCAL = {
        32'h6d55ae58, 32'h00007fff, 32'h000d0001, 32'h000000fa,
        32'h00100001, 32'h00000002, 32'h000e0001, 32'h00000003,
        32'h000f0001, 32'h00000001, 32'h00000006, 32'h00000001,
        32'h000c0003, 32'h0fffffff, 32'h00001388, 32'h00000004,
        32'h000b0003, 32'h000000fa, 32'h0003ff10, 32'h00090002,
        32'h00000200, 32'h00000001, 32'h00070002, 32'h00000120,
        32'h00050001, 32'h00080920, 32'h00040910, 32'h00020908,
        32'h00010904, 32'h00080004, 32'h00140020, 32'h00080010,
        32'h00040008, 32'h00020404, 32'h00040004, 32'h000003e8,
        32'h3b9aca00, 32'h00030002, 32'h00000a00, 32'h00020001,
        32'h00646564, 32'h65656e20, 32'h74736166, 32'h00010003,
        32'h0000002b, 32'h44520100
    };
    localparam [32*46-1:0] INPUTS_CAL = {
        32'hd952efc6, 32'h00007fff, 32'h000d0001, 32'h000000fa,
        32'h00100001, 32'h00000002, 32'h000e0001, 32'h00000003,
        32'h000f0001, 32'h00000001, 32'h00000006, 32'h00000001,
        32'h000c0003, 32'h0fffffff, 32'h00001388, 32'h00000004,
        32'h000b0003, 32'h000000fa, 32'h0003ff10, 32'h00090002,
        32'h00000200, 32'h00000003, 32'h00070002, 32'h00000120,
        32'h00050001, 32'h00080920, 32'h00040910, 32'h00020908,
        32'h00010904, 32'h00080004, 32'h00140020, 32'h00080010,
        32'h00040008, 32'h00020404, 32'h00040004, 32'h000003e8,
        32'h3b9aca00, 32'h00030002, 32'h00000a00, 32'h00020001,
        32'h00646564, 32'h65656e20, 32'h74736166, 32'h00010003,
        32'h0000002b, 32'h44520100
    };
    localparam PATTERN_WORDS = 48;
    localparam [32*48-1:0] PATTERN_UNCAL = {
        32'hbdaf559d, 32'h00007fff, 32'h000d0001, 32'h000000fa,
        32'h00100001, 32'h00000002, 32'h000e0001, 32'h00000003,
        32'h000f0001, 32'h00000001, 32'h00000006, 32'h00000001,
        32'h000c0003, 32'h0fffffff, 32'h00001388, 32'h00000004,
        32'h000b0003, 32'h000000fa, 32'h0003ff10, 32'h00090002,
        32'h00000200, 32'h00000001, 32'h00070002, 32'h00000120,
        32'h00050001, 32'h00080920, 32'h00040910, 32'h00020908,
        32'h00010904, 32'h00080004, 32'h00140020, 32'h00080010,
        32'h00040008, 32'h00020404, 32'h00040004, 32'h000003e8,
        32'h3b9aca00, 32'h00030002, 32'h00000a00, 32'h00020001,
        32'h006e7265, 32'h74746170, 32'h20646564, 32'h65656e20,
        32'h74736166, 32'h00010005, 32'h0000002d, 32'h44520100
    };
    localparam [32*48-1:0] PATTERN_CAL = {
        32'h09a81403, 32'h00007fff, 32'h000d0001, 32'h000000fa,
        32'h00100001, 32'h00000002, 32'h000e0001, 32'h00000003,
        32'h000f0001, 32'h00000001, 32'h00000006, 32'h00000001,
        32'h000c0003, 32'h0fffffff, 32'h00001388, 32'h00000004,
        32'h000b0003, 32'h000000fa, 32'h0003ff10, 32'h00090002,
        32'h00000200, 32'h00000003, 32'h00070002, 32'h00000120,
        32'h00050001, 32'h00080920, 32'h00040910, 32'h00020908,
        32'h00010904, 32'h00080004, 32'h00140020, 32'h00080010,
        32'h00040008, 32'h00020404, 32'h00040004, 32'h000003e8,
        32'h3b9aca00, 32'h00030002, 32'h00000a00, 32'h00020001,
        32'h006e7265, 32'h74746170, 32'h20646564, 32'h65656e20,
        32'h74736166, 32'h00010005, 32'h0000002d, 32'h44520100
    };
    localparam WORDS = PATTERN != 0 ? PATTERN_WORDS : INPUTS_WORDS;
    localparam [32*64-1:0] UNCAL = PATTERN != 0 ? PATTERN_UNCAL : INPUTS_UNCAL;
    localparam [32*64-1:0] CAL = PATTERN != 0 ? PATTERN_CAL : INPUTS_CAL;
    assign last = WORDS - 1;
    assign uncalibrated = UNCAL;
    assign calibrated = CAL;
endmodule

`default_nettype wire
