// SPDX-License-Identifier: Apache-2.0
//
// Checks send_top in a simulator against a model of the receiving end as
// firmware/hspi-research.md describes the MCU's block: it answers a request with ready after a
// while, takes a word at every rising edge of the link's clock while valid is high, and takes
// the request going low for the end of the frame. Then it checks the frame as the block
// would, with a CRC-32 worked out byte by byte here and not with the design's own function,
// and as the firmware will: the number in the header counts up from 0, the free bits hold the
// frame's count, and word i of frame n is {n, i}.
//
// Besides the frames it checks the wire: valid has no gaps, there are at least 7 periods
// between ready and the first word, the request falls a period after valid, the words,
// valid and request do not change at the edge the MCU takes them on (so they stand still
// for a clock of 50 MHz either side), the data lines are let go outside a frame, and the
// design's own ready stays low. It asks for frames one at a time, three at once, and with
// the ready held back, and checks that none comes that was not asked for, and that the
// level of the credit line at the start counts for nothing.
// WORDS is 5 here. It ends with "PASS" or stops at the first thing that is wrong.
//
//   iverilog -g2005 -o send_tb.vvp gateware/send/sim/send_tb.v gateware/send/rtl/send_top.v gateware/send/rtl/hspi_sender.v
//   vvp send_tb.vvp

`timescale 1ns / 1ps
`default_nettype none

module send_tb;

    localparam WORDS = 5;

    reg clk = 1'b0;
    always #10 clk = ~clk;  // 50 MHz

    reg         mcu_ready = 1'b0;
    reg         credit = 1'b1;   // high from the start: that is not a credit
    wire [3:0]  to_mcu;
    wire [31:0] mcu_data;
    wire        led_red_n, led_green_n, led_blue_n;
    wire [3:0]  pwm_out;

    // Weak pulls, so that a line nobody drives reads as z here and not as a level.
    send_top #(
        .WORDS(WORDS),
        .TICK_BITS(4)
    ) dut (
        .clk_50m(clk),
        .from_mcu({credit, mcu_ready, 3'b010}),
        .to_mcu(to_mcu),
        .mcu_data(mcu_data),
        .led_red_n(led_red_n),
        .led_green_n(led_green_n),
        .led_blue_n(led_blue_n),
        .pwm_out(pwm_out)
    );

    wire link_clock = to_mcu[0];
    wire request = to_mcu[1];
    wire valid = to_mcu[2];

    task fail(input [8*90-1:0] why);
        begin
            $display("FAIL at %0t ps, frame %0d: %0s", $time, frames, why);
            $finish;
        end
    endtask

    // ---- CRC-32 byte by byte, lowest byte of a word first ----
    reg [31:0] crc;
    task crc_byte(input [7:0] value);
        integer bit;
        begin
            crc = crc ^ {24'd0, value};
            for (bit = 0; bit < 8; bit = bit + 1)
                crc = crc[0] ? (crc >> 1) ^ 32'hEDB8_8320 : crc >> 1;
        end
    endtask
    task crc_word(input [31:0] value);
        begin
            crc_byte(value[7:0]);
            crc_byte(value[15:8]);
            crc_byte(value[23:16]);
            crc_byte(value[31:24]);
        end
    endtask

    // ---- the receiving end ----
    integer    frames = 0;          // good frames so far
    integer    delay = 3;           // periods from request to ready
    reg        hold_ready = 1'b0;   // the test holds the ready back
    integer    since_request = 0;
    integer    since_ready = 0;     // periods with ready high before the first word
    integer    count = 0;           // words of the frame in work
    reg        in_frame = 1'b0;     // a word has been taken and the request is still high
    reg        valid_ended = 1'b0;
    reg [31:0] words [0:1100];
    integer    word;

    always @(posedge link_clock) begin
        if (to_mcu[3] !== 1'b0) fail("the design's ready for the MCU's frames is not low");

        // ready follows request after `delay` periods, and falls a period after it
        if (request && !hold_ready) begin
            since_request = since_request + 1;
            if (since_request > delay) mcu_ready <= 1'b1;
        end else begin
            since_request = 0;
            mcu_ready <= 1'b0;
        end

        if (valid) begin
            if (!request) fail("valid without the request");
            if (!mcu_ready) fail("valid without the MCU's ready");
            if (valid_ended) fail("valid came back within a frame");
            if (count == 0 && since_ready < 7) fail("fewer than 7 periods between ready and the first word");
            if (^mcu_data === 1'bx) fail("a word with a line not driven");
            words[count] = mcu_data;
            count = count + 1;
            in_frame = 1'b1;
            if (count > WORDS + 2) fail("the frame is too long");
        end else begin
            // the request outlasts valid by a period, as the MCU's own frames have it
            if (in_frame && !valid_ended && !request) fail("the request fell with valid, not after it");
            if (in_frame) valid_ended = 1'b1;
            if (mcu_data !== 32'bz) fail("the data lines are driven outside a frame");
            if (request && mcu_ready) since_ready = since_ready + 1; else since_ready = 0;
        end

        if (!request && in_frame) begin
            // the frame is over: check it
            if (count != WORDS + 2) fail("the frame does not have a header, the payload and a CRC");
            if (words[0][31:30] !== 2'b00) fail("the two top bits of the header are not 0");
            if (words[0][29:26] !== frames[3:0]) fail("the header's number is not the count of frames so far");
            if (words[0][25:0] !== frames[25:0]) fail("the header's free bits are not the frame's count");
            crc = 32'hFFFF_FFFF;
            for (word = 0; word < WORDS + 1; word = word + 1) crc_word(words[word]);
            if (words[WORDS + 1] !== ~crc) fail("the CRC is wrong");
            for (word = 0; word < WORDS; word = word + 1)
                if (words[word + 1] !== {frames[15:0], word[15:0]}) fail("a payload word is not {frame, index}");
            frames = frames + 1;
            in_frame = 1'b0;
            valid_ended = 1'b0;
            count = 0;
        end
    end

    // ---- the wire: nothing moves at the edge the MCU takes it on ----
    // The link's clock rises at a rising edge of clk, and the lines can only change at such
    // an edge. So if they did not change at the edge at which the link's clock rose, they
    // stood still for a whole clock of 50 MHz before it and stand still for one after it.
    reg [33:0] seen_before = 34'd0;
    reg        clock_before = 1'b0;
    wire [33:0] seen = {request, valid, valid ? mcu_data : 32'd0};
    always @(negedge clk) begin
        if (link_clock && !clock_before && seen !== seen_before)
            fail("a line changed at the edge the MCU takes it on");
        seen_before = seen;
        clock_before = link_clock;
        if (led_red_n !== 1'b1) fail("red is on");
        if (pwm_out !== 4'b0000) fail("a PWM output is not low");
        if (led_green_n === 1'b0 && led_blue_n === 1'b0) fail("green and blue at once");
    end

    task wait_frames(input integer target, input integer limit);
        integer clocks;
        begin
            clocks = 0;
            while (frames < target && clocks < limit) begin
                @(negedge clk);
                clocks = clocks + 1;
            end
            if (frames < target) fail("a frame that was asked for did not come");
        end
    endtask

    task quiet(input integer clocks);
        integer was;
        begin
            was = frames;
            repeat (clocks) @(negedge clk);
            if (frames != was || request) fail("a frame came that was not asked for");
        end
    endtask

    integer round;
    initial begin
        // the credit line is high from the start, and nothing may come of that
        quiet(200);
        // one at a time, with the ready coming sooner and later
        for (round = 0; round < 20; round = round + 1) begin
            delay = round % 7;
            credit = ~credit;
            wait_frames(round + 1, 400);
            quiet(60);
        end
        // three asked for while the first is still going out
        credit = ~credit;
        repeat (40) @(negedge clk);
        credit = ~credit;
        repeat (6) @(negedge clk);
        credit = ~credit;
        wait_frames(23, 1500);
        quiet(200);
        // the ready held back: the request waits, and the frame comes when it is given
        hold_ready = 1'b1;
        credit = ~credit;
        repeat (300) @(negedge clk);
        if (!request) fail("the request did not wait for the ready");
        if (frames != 23) fail("a frame went out without the ready");
        hold_ready = 1'b0;
        wait_frames(24, 400);
        quiet(200);
        // green after a frame, not long after
        if (led_green_n !== 1'b1) fail("green is still on long after the last frame");
        $display("PASS: %0d frames", frames);
        $finish;
    end

    initial begin
        #50_000_000;
        fail("the check did not end");
    end

endmodule

`default_nettype wire
