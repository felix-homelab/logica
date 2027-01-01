// SPDX-License-Identifier: Apache-2.0
//
// The report of the release design for the DLA-16 Plus (devices/fnirsi-dla/protocol,
// design::fast_dla16; issue #454), written by
// `cargo run -p logica-fnirsi-dla-protocol --example design_report verilog dla16`: do not
// edit. As rtl/fast_needed_report.v but for the name, 16 inputs, no 32 lanes and the model. It has
// that module's name, so that rtl/fast_design.v stays the same: a build takes one of the two.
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
    localparam INPUTS_WORDS = 44;
    localparam [32*44-1:0] INPUTS_UNCAL = {
        32'h420d09f3, 32'h00007fff, 32'h000d0001, 32'h000000fc,
        32'h00100001, 32'h00000002, 32'h000e0001, 32'h00000003,
        32'h000f0001, 32'h00000001, 32'h00000006, 32'h00000001,
        32'h000c0003, 32'h0fffffff, 32'h00001388, 32'h00000004,
        32'h000b0003, 32'h000000fa, 32'h0003ff10, 32'h00090002,
        32'h00000200, 32'h00000001, 32'h00070002, 32'h00000110,
        32'h00050001, 32'h00040910, 32'h00020908, 32'h00010904,
        32'h00080003, 32'h00080010, 32'h00040008, 32'h00020404,
        32'h00040003, 32'h000003e8, 32'h3b9aca00, 32'h00030002,
        32'h00000a00, 32'h00020001, 32'h00003631, 32'h616c6420,
        32'h74736166, 32'h00010003, 32'h00000029, 32'h44520100
    };
    localparam [32*44-1:0] INPUTS_CAL = {
        32'hf60a486d, 32'h00007fff, 32'h000d0001, 32'h000000fc,
        32'h00100001, 32'h00000002, 32'h000e0001, 32'h00000003,
        32'h000f0001, 32'h00000001, 32'h00000006, 32'h00000001,
        32'h000c0003, 32'h0fffffff, 32'h00001388, 32'h00000004,
        32'h000b0003, 32'h000000fa, 32'h0003ff10, 32'h00090002,
        32'h00000200, 32'h00000003, 32'h00070002, 32'h00000110,
        32'h00050001, 32'h00040910, 32'h00020908, 32'h00010904,
        32'h00080003, 32'h00080010, 32'h00040008, 32'h00020404,
        32'h00040003, 32'h000003e8, 32'h3b9aca00, 32'h00030002,
        32'h00000a00, 32'h00020001, 32'h00003631, 32'h616c6420,
        32'h74736166, 32'h00010003, 32'h00000029, 32'h44520100
    };
    localparam PATTERN_WORDS = 46;
    localparam [32*46-1:0] PATTERN_UNCAL = {
        32'h25a3b83d, 32'h00007fff, 32'h000d0001, 32'h000000fc,
        32'h00100001, 32'h00000002, 32'h000e0001, 32'h00000003,
        32'h000f0001, 32'h00000001, 32'h00000006, 32'h00000001,
        32'h000c0003, 32'h0fffffff, 32'h00001388, 32'h00000004,
        32'h000b0003, 32'h000000fa, 32'h0003ff10, 32'h00090002,
        32'h00000200, 32'h00000001, 32'h00070002, 32'h00000110,
        32'h00050001, 32'h00040910, 32'h00020908, 32'h00010904,
        32'h00080003, 32'h00080010, 32'h00040008, 32'h00020404,
        32'h00040003, 32'h000003e8, 32'h3b9aca00, 32'h00030002,
        32'h00000a00, 32'h00020001, 32'h00006e72, 32'h65747461,
        32'h70203631, 32'h616c6420, 32'h74736166, 32'h00010005,
        32'h0000002b, 32'h44520100
    };
    localparam [32*46-1:0] PATTERN_CAL = {
        32'h91a4f9a3, 32'h00007fff, 32'h000d0001, 32'h000000fc,
        32'h00100001, 32'h00000002, 32'h000e0001, 32'h00000003,
        32'h000f0001, 32'h00000001, 32'h00000006, 32'h00000001,
        32'h000c0003, 32'h0fffffff, 32'h00001388, 32'h00000004,
        32'h000b0003, 32'h000000fa, 32'h0003ff10, 32'h00090002,
        32'h00000200, 32'h00000003, 32'h00070002, 32'h00000110,
        32'h00050001, 32'h00040910, 32'h00020908, 32'h00010904,
        32'h00080003, 32'h00080010, 32'h00040008, 32'h00020404,
        32'h00040003, 32'h000003e8, 32'h3b9aca00, 32'h00030002,
        32'h00000a00, 32'h00020001, 32'h00006e72, 32'h65747461,
        32'h70203631, 32'h616c6420, 32'h74736166, 32'h00010005,
        32'h0000002b, 32'h44520100
    };
    localparam WORDS = PATTERN != 0 ? PATTERN_WORDS : INPUTS_WORDS;
    localparam [32*64-1:0] UNCAL = PATTERN != 0 ? PATTERN_UNCAL : INPUTS_UNCAL;
    localparam [32*64-1:0] CAL = PATTERN != 0 ? PATTERN_CAL : INPUTS_CAL;
    assign last = WORDS - 1;
    assign uncalibrated = UNCAL;
    assign calibrated = CAL;
endmodule

`default_nettype wire
