// SPDX-License-Identifier: Apache-2.0
//
// The status light of the fast design (issue #241; devices/fnirsi-dla/docs/packed-stream.md,
// "Settings frames", light): the MCU says the base state in a light frame, and the design shows
// over it what only it knows: that it waits for the trigger, captures, or dropped samples. No
// build has it in yet; the builds' light is stream_core.v's.
//
// **What each state looks like is the table below and nothing else** (#241, section 5). Only
// waiting for the trigger blinks. To change one, change its line here and in sim/light_tb.v.

`timescale 1ns / 1ps
`default_nettype none

module fast_light #(
    parameter TICK_BITS = 25,       // red lasts 2^TICK_BITS clocks, and a blink is as long on as off:
                                    // 0.34 s at 100 MHz
    parameter DIM_BITS = 12         // a dimmed green goes on and off once in 2^DIM_BITS clocks, 8 or
                                    // more: 24 kHz at 100 MHz, which nobody sees
) (
    input  wire         clk,
    // fast_settings.v's, on the link's clock
    input  wire [1:0]   state,      // off 0, ready 1, on USB 2 2, fault 3
    input  wire         given,      // a light frame was taken since the design was loaded
    input  wire         waiting,    // for the trigger, on any clock
    input  wire         capturing,  // on `clk`
    input  wire         lost,       // samples were dropped, a clock is enough, on `clk`
    output wire         led_red_n,  // on when low
    output wire         led_green_n,
    output wire         led_blue_n
);
    // ---- what the states look like: whether it blinks, whether its green is dimmed, then red,
    // green, blue ----
    localparam [4:0] NO_FRAME  = 5'b0_1_110;    // orange: just started
    localparam [4:0] OFF       = 5'b0_0_000;    // off
    localparam [4:0] READY     = 5'b0_0_111;    // white
    localparam [4:0] USB_2     = 5'b0_0_110;    // yellow: on USB 2, which cannot capture
    localparam [4:0] FAULT     = 5'b0_0_100;    // red
    // over any of those, the last of these that is so
    localparam [4:0] CAPTURING = 5'b0_0_101;    // purple
    localparam [4:0] WAITING   = 5'b1_0_001;    // blue, blinking
    localparam [4:0] DROPPED   = 5'b0_0_100;    // red, for 2^TICK_BITS clocks
    // a dimmed green is on for this many 256ths of the time: with red on all the time, orange.
    // To be judged by eye on the device
    localparam [7:0] GREEN_SHARE = 8'd64;

    // ---- the other clocks' ----
    // the state's bits may be met a clock apart: taken when they were the same twice
    reg  [3:0]  met = 4'd0, seen = 4'd0, before = 4'd0;
    reg  [2:0]  base = 3'd0;
    reg         waits = 1'b0;
    always @(posedge clk) begin
        met <= {waiting, given, state};
        seen <= met;
        before <= seen;
        if (seen[2:0] == before[2:0]) base <= before[2:0];
        waits <= seen[3];
    end

    // ---- the times ----
    reg  [TICK_BITS:0]  count = {(TICK_BITS + 1) {1'b0}};
    reg  [TICK_BITS:0]  red_left = {(TICK_BITS + 1) {1'b0}};
    wire                red = red_left != {(TICK_BITS + 1) {1'b0}};
    always @(posedge clk) begin
        count <= count + 1'b1;
        if (lost) red_left <= {1'b1, {TICK_BITS{1'b0}}};
        else if (red) red_left <= red_left - 1'b1;
    end

    // ---- the light ----
    wire [4:0]  shows = red ? DROPPED : waits ? WAITING : capturing ? CAPTURING
                      : !base[2] ? NO_FRAME
                      : base[1:0] == 2'd0 ? OFF : base[1:0] == 2'd1 ? READY : base[1:0] == 2'd2 ? USB_2 : FAULT;
    reg  [2:0]  dark = 3'b111;
    wire        lit = count[TICK_BITS] || !shows[4];
    wire        green_lit = lit && (count[DIM_BITS-1 -: 8] < GREEN_SHARE || !shows[3]);
    always @(posedge clk) dark <= ~(shows[2:0] & {lit, green_lit, lit});
    assign {led_red_n, led_green_n, led_blue_n} = dark;

endmodule

`default_nettype wire
