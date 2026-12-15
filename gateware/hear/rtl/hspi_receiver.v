// SPDX-License-Identifier: Apache-2.0
//
// Receives frames from the HSPI block of the MCU, a CH569, as that block sends them
// (firmware/hspi-research.md, sections 2 and 3): the MCU raises its request, we raise ready,
// and while its valid is high the data lines hold one word in each period of its clock: a
// header with the frame's number and 26 free bits, the payload, and a CRC-32 of both. Valid
// may drop in the middle of a frame; only the periods in which it is high count. The request
// going low ends the frame.
//
// `clk` is the MCU's own clock, HTCLK, on which it changes its lines where the clock falls
// (the block's AUX bit 0 set, as our firmware has it). Everything is taken where it rises:
// one clock, nothing to cross.
//
// Ready is raised only while `allow` is high: the design's own sender must be idle, since the
// 32 data lines are shared, and must not start while `busy` is high. The block itself gives
// no way to resolve both ends asking at once that this design relies on; the firmware sends
// only when it has asked for nothing.

`default_nettype none

module hspi_receiver #(
    // The payload words kept: 2^KEEP_BITS - 1 at most (one more place takes the CRC).
    parameter KEEP_BITS = 4
) (
    input  wire        clk,
    input  wire        allow,
    output wire        busy,
    // The MCU's lines: its request and valid, and the data lines as they read.
    input  wire        mcu_request,
    input  wire        mcu_valid,
    input  wire [31:0] mcu_data,
    output reg         ready = 1'b0,
    // Every word after the header, the CRC included, as it comes: `put` high, the word and
    // its place from 0. A frame longer than the places writes over the last one.
    output reg                 put = 1'b0,
    output reg [KEEP_BITS-1:0] put_at = {KEEP_BITS{1'b0}},
    output reg [31:0]          put_word = 32'd0,
    // High for one clock when a frame has ended, with what it was.
    output reg         done = 1'b0,
    output reg         good = 1'b0,     // its CRC was right
    output reg  [3:0]  number = 4'd0,   // the number in its header
    output reg  [25:0] user = 26'd0,    // the free bits of its header
    output reg  [10:0] words = 11'd0    // its payload words
);

    function [31:0] crc32_word(input [31:0] before, input [31:0] value);
        integer bit;
        reg [31:0] now;
        begin
            now = before ^ value;  // the bytes go in lowest first, as do their bits
            for (bit = 0; bit < 32; bit = bit + 1)
                now = now[0] ? (now >> 1) ^ 32'hEDB8_8320 : now >> 1;
            crc32_word = now;
        end
    endfunction

    reg [11:0] count = 12'd0;           // words of this frame so far
    reg [31:0] crc_all = 32'hFFFF_FFFF; // over every word so far
    reg [31:0] crc_before = 32'hFFFF_FFFF; // over all but the latest, which may be the CRC
    reg [31:0] latest = 32'd0;
    reg [31:0] header = 32'd0;

    assign busy = ready || mcu_request;

    always @(posedge clk) begin
        put <= 1'b0;
        done <= 1'b0;
        if (!ready) begin
            count <= 12'd0;
            crc_all <= 32'hFFFF_FFFF;
            crc_before <= 32'hFFFF_FFFF;
            if (mcu_request && allow) ready <= 1'b1;
        end else if (!mcu_request) begin
            // the end of the frame: the latest word was its CRC
            ready <= 1'b0;
            if (count >= 12'd2) begin
                done <= 1'b1;
                good <= latest == ~crc_before;
                number <= header[29:26];
                user <= header[25:0];
                words <= count[10:0] - 11'd2;
            end
        end else if (mcu_valid) begin
            count <= count + 12'd1;
            crc_before <= crc_all;
            crc_all <= crc32_word(crc_all, mcu_data);
            latest <= mcu_data;
            if (count == 12'd0) begin
                header <= mcu_data;
            end else begin
                put <= 1'b1;
                put_word <= mcu_data;
                put_at <= count - 12'd1 > {KEEP_BITS{1'b1}} ? {KEEP_BITS{1'b1}} : count[KEEP_BITS-1:0] - 1'b1;
            end
        end
    end

endmodule

`default_nettype wire
