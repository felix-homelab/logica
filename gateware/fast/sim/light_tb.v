// SPDX-License-Identifier: Apache-2.0
//
// The status light (rtl/fast_light.v) behind the settings frames (rtl/fast_settings.v) and the
// design's receiver, as the MCU sets it, with short times:
//
// - every state the MCU can say, and none said yet, each with every mix of waiting, capturing and
//   dropping, looks as `looks` below says, watched over four blinks;
// - red begins at once and lasts 2^TICK_BITS clocks from the last drop, past the capture's end;
// - a dimmed green (no frame yet: orange) is on for a quarter of the time, 10,000 times a second or
//   more, with the red on without a gap; in every other state a colour is fully on or off;
// - a start, a stop, other frames and light frames that are refused change nothing;
// - FRAMES states at random;
// - the real times: red for about 0.3 s, a blink about every 0.7 s.

`default_nettype none
`timescale 1ns / 1ps

module light_tb;
    parameter FRAMES = 150;
    localparam TICK_BITS = 9;
    localparam DIM_BITS = 8;
    localparam DIM = 1 << DIM_BITS;     // clocks a dimmed green takes to go on and off
    localparam HALF = 1 << TICK_BITS;   // clocks a blink is on
    localparam SETTLE = 12;             // clocks until a change must show

    reg link = 1'b0;                    // 120 MHz
    always #4.167 link = !link;
    reg clk = 1'b0;                     // 100 MHz
    always #5 clk = !clk;

    reg         request = 1'b0, valid = 1'b0;
    reg  [31:0] data = 32'd0;
    wire        ready, put, done, good;
    wire [6:0]  put_at;
    wire [31:0] put_word;
    wire [25:0] user;
    wire [10:0] words;
    hspi_receiver #(.KEEP_BITS(7)) receiver (
        .clk(link), .allow(1'b1), .busy(), .mcu_request(request), .mcu_valid(valid), .mcu_data(data),
        .ready(ready), .put(put), .put_at(put_at), .put_word(put_word), .done(done), .good(good),
        .number(), .user(user), .words(words));
    wire [32*6-1:0] status;
    wire [1:0]  state;
    wire        given;
    fast_settings #(.LIGHT(1)) settings (
        .clk(link), .put(put), .put_at(put_at), .put_word(put_word), .done(done), .good(good),
        .user(user), .words(words), .status(status),
        .table_clk(1'b0), .table_at(7'd0), .table_word(), .table_bank(),
        .table_given(), .table_held(1'b0), .trigger_state(2'd0), .trigger_level(5'd0),
        .outputs_new(), .outputs_align(), .outputs_on(), .outputs_period(), .outputs_high(),
        .light(state), .light_given(given));
    reg         waiting = 1'b0, capturing = 1'b0, lost = 1'b0;
    wire        red_n, green_n, blue_n;
    fast_light #(.TICK_BITS(TICK_BITS), .DIM_BITS(DIM_BITS)) dut (
        .clk(clk), .state(state), .given(given), .waiting(waiting), .capturing(capturing), .lost(lost),
        .led_red_n(red_n), .led_green_n(green_n), .led_blue_n(blue_n));
    wire [2:0]  lit = ~{red_n, green_n, blue_n};

    // the light with its real times, for them only
    fast_light real_times (.clk(1'b0), .state(2'd0), .given(1'b0), .waiting(1'b0), .capturing(1'b0), .lost(1'b0),
        .led_red_n(), .led_green_n(), .led_blue_n());

    integer seed = 1;
    integer said = -1;                  // the state the last right frame said, -1 before any
    integer checks = 0;
    task fail(input [8*70-1:0] why);
        begin
            $display("FAIL: %0s (said %0d, waiting %b, capturing %b, lit %b, %0t)", why, said, waiting, capturing, lit, $time);
            $finish;
        end
    endtask

    // ---- the table of #241, section 5: blinks, green dimmed, red, green, blue ----
    function [4:0] looks(input integer base, input is_waiting, input is_capturing);
        if (is_waiting) looks = 5'b1_0_001;             // blue, blinking
        else if (is_capturing) looks = 5'b0_0_101;      // purple
        else case (base)
            -1: looks = 5'b0_1_110;                     // no frame yet: orange
            0: looks = 5'b0_0_000;                      // off
            1: looks = 5'b0_0_111;                      // ready: white
            2: looks = 5'b0_0_110;                      // on USB 2: yellow
            default: looks = 5'b0_0_100;                // fault: red
        endcase
    endfunction

    // four blinks long: the colour and no other, as long on as off if it blinks; with a dimmed
    // green the red without a gap, and the green on for a quarter of every period, once
    integer k, on_for, turns, green_for;
    reg [2:0] was;
    reg [4:0] want;
    task watch;
        begin
            want = looks(said, waiting, capturing);
            repeat (SETTLE) @(negedge clk);
            on_for = 0;
            turns = 0;
            green_for = 0;
            was = lit;
            for (k = 0; k < 8 * HALF; k = k + 1) begin
                if (^lit === 1'bx) fail("the light is not driven");
                if (want[3]) begin
                    if (!lit[2]) fail("the red has a gap");
                    if (lit[0]) fail("another colour");
                    if (lit[1]) green_for = green_for + 1;
                    if (k % DIM == DIM - 1) begin
                        if (green_for != DIM / 4) fail("the green is not on for a quarter of the time");
                        green_for = 0;
                    end
                end else if (lit != 3'd0 && lit != want[2:0]) fail("another colour");
                if (lit == want[2:0]) on_for = on_for + 1;
                if (lit != was) turns = turns + 1;
                was = lit;
                @(negedge clk);
            end
            if (lit != was) turns = turns + 1;
            if (want[3]) begin
                if (turns != 2 * (8 * HALF / DIM)) fail("the green is not on once a period");
            end else if (!want[4] && on_for != 8 * HALF) fail("it is not steady");
            if (want[4] && (on_for != 4 * HALF || turns != 8)) fail("it does not blink as long on as off");
            checks = checks + 1;
        end
    endtask

    // drops samples for a clock, again `more` + 1 clocks later if `more` is not 0, and measures the red
    task drop(input integer more, input ends);
        integer red_for;
        begin
            @(negedge clk) lost = 1'b1;
            @(negedge clk) lost = 1'b0;
            if (ends) capturing = 1'b0;
            @(negedge clk);
            for (red_for = 0; red_for < HALF + (more != 0 ? more + 1 : 0); red_for = red_for + 1) begin
                if (lit != 3'b100) fail("it is not red after a drop");
                lost = more != 0 && red_for == more - 1;
                @(negedge clk);
            end
            lost = 1'b0;
            // red goes on only where the state itself is red, or orange with its green off
            want = looks(said, waiting, capturing);
            if (lit == 3'b100 && want[2:0] != 3'b100 && !want[3]) fail("it is red for too long");
        end
    endtask

    // ---- a frame ----
    reg  [31:0] payload [0:15];
    function [31:0] crc32_word(input [31:0] before, input [31:0] value);
        integer bit_at;
        begin
            crc32_word = before ^ value;
            for (bit_at = 0; bit_at < 32; bit_at = bit_at + 1)
                crc32_word = crc32_word[0] ? (crc32_word >> 1) ^ 32'hEDB8_8320 : crc32_word >> 1;
        end
    endfunction
    integer number = 0;
    task send(input [25:0] kind, input integer count, input broken);
        integer word_at;
        reg [31:0] value, sum;
        begin
            @(negedge link) request = 1'b1;
            while (!ready) @(negedge link);
            sum = 32'hFFFF_FFFF;
            for (word_at = 0; word_at < count + 2; word_at = word_at + 1) begin
                value = word_at == 0 ? {2'b00, number[3:0], kind} : word_at <= count ? payload[word_at - 1]
                      : ~sum ^ (broken ? 32'd1 << ($urandom(seed) % 32) : 32'd0);
                sum = crc32_word(sum, value);
                data = value;
                valid = 1'b1;
                @(negedge link);
            end
            valid = 1'b0;
            request = 1'b0;
            number = number + 1;
            repeat (8) @(negedge link);
        end
    endtask
    task say(input integer to);
        begin
            payload[0] = {16'h5A00 + number[15:0], 4'd0, to[3:0], 8'd1};
            send(26'd6, 1, 1'b0);
            said = to;
        end
    endtask

    // everything that must not change the light
    task others;
        integer n;
        begin
            for (n = 0; n < 16; n = n + 1) payload[n] = $urandom(seed);
            send(26'd1, 12, 1'b0);                      // a start
            send(26'd2, 1, 1'b0);                       // a stop
            payload[0] = 32'h0000_0001 | ((said == 1 ? 32'd3 : 32'd1) << 8);
            send(26'd6, 1, 1'b1);                       // a wrong CRC
            payload[0] = payload[0] + 32'd1;
            send(26'd6, 1, 1'b0);                       // another version
            payload[0] = 32'h0000_0401 | ((said == 1 ? 32'd3 : 32'd1) << 8);
            send(26'd6, 1, 1'b0);                       // a state there is not
            payload[0] = 32'h0000_0001 | ((said == 1 ? 32'd3 : 32'd1) << 8);
            send(26'd5, 1, 1'b0);                       // outputs, which this build has not
        end
    endtask

    integer base, mix, i;
    initial begin
        if (lit != 3'd0) fail("it is lit before the first clock");
        for (base = -1; base < 4; base = base + 1) begin
            if (base >= 0) say(base);
            others;
            for (mix = 0; mix < 4; mix = mix + 1) begin
                {waiting, capturing} = mix[1:0];
                watch;
                drop(0, 1'b0);
                watch;
                drop(HALF / 2, 1'b0);                   // a second drop while it is red
                watch;
            end
            waiting = 1'b0;
            capturing = 1'b1;
            repeat (SETTLE) @(negedge clk);
            drop(0, 1'b1);                              // the capture ends right after the drop
            watch;
        end
        for (i = 0; i < FRAMES; i = i + 1) begin
            if ($urandom(seed) % 3 == 0) others;
            else say($urandom(seed) % 4);
            {waiting, capturing} = $urandom(seed);
            if ($urandom(seed) % 2 == 0) begin
                repeat (SETTLE) @(negedge clk);
                drop($urandom(seed) % HALF, 1'b0);
            end
            watch;
        end
        // 100 MHz: 2^25 clocks are 0.34 s, on and off together 0.67 s
        if (real_times.TICK_BITS != 25) fail("the times are not about 0.3 s");
        // 100 MHz: at least 10,000 times a second
        if (100_000_000 >> real_times.DIM_BITS < 10_000) fail("a dimmed green could be seen to flicker");
        $display("PASS: %0d looks over four blinks each, %0d frames", checks, number);
        $finish;
    end
endmodule

`default_nettype wire
