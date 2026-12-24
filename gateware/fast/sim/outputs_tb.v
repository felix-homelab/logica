// SPDX-License-Identifier: Apache-2.0
//
// The signal outputs (rtl/fast_outputs.v) behind the settings frames (rtl/fast_settings.v) and the
// design's receiver, as the MCU sets them: every level of the four pins, a unit of 5 ns at a time,
// must be what the last outputs frame that was right says.
//
// - All off after load, and off is low; a start, a stop, other frames and frames that are refused
//   change nothing: an output that is off stays off, one that is on goes on in its phase.
// - An output that a frame leaves as it was goes on in its phase; a changed or new one is low for
//   at most SETTLE units after the frame, then begins with its high time.
// - With align all that are on begin in the same unit.
// - 20 MHz, 3.333 MHz, 1 kHz and 1 Hz with 0, 50 and 100 %, FRAMES frames at random, and frames
//   close behind each other. For 1 Hz the counter is set on by hand to near the period's end.
// - A change while the one before is still read starts nothing in between.
// - A clock that is not good switches all off; good again, they are what the frame said.

`default_nettype none
`timescale 1ns / 1ps

module outputs_tb;
    parameter FRAMES = 1500;
    localparam SETTLE = 60;             // units from a frame's end until the outputs are its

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
    wire        change, align;
    wire [3:0]  on, pins;
    wire [111:0] period, high;
    fast_settings #(.OUTPUTS(1)) settings (
        .clk(link), .put(put), .put_at(put_at), .put_word(put_word), .done(done), .good(good),
        .user(user), .words(words), .status(status),
        .table_clk(1'b0), .table_at(7'd0), .table_word(), .table_bank(),
        .table_given(), .table_held(1'b0), .trigger_state(2'd0), .trigger_level(5'd0),
        .outputs_new(change), .outputs_align(align), .outputs_on(on), .outputs_period(period), .outputs_high(high),
        .light(), .light_given());
    reg         by_hand = 1'b0;         // the outputs' settings from here, not from fast_settings
    reg         hand_change = 1'b0;
    reg  [3:0]  hand_on = 4'd0;
    reg  [27:0] hand_period = 28'd8, hand_high = 28'd4;
    reg         clk_good = 1'b1;
    fast_outputs #(.IO_REGISTERS(0)) dut (
        .clk(clk), .ready(clk_good), .change(by_hand ? hand_change : change), .align(!by_hand && align),
        .on(by_hand ? hand_on : on), .period(by_hand ? {4{hand_period}} : period),
        .high(by_hand ? {4{hand_high}} : high),
        .pwm_out(pins));

    integer seed = 1;
    integer frame = 0;
    // ---- what each pin must do ----
    // An output is off, as its setting says from a known unit on, or changing. While it changes its
    // levels are kept; after SETTLE units they must be those of before up to some unit, then low,
    // then, if it is on, the new setting's from the start of its period.
    localparam OFF = 0, CHANGES = 1, IS = 2;
    integer     state [0:3];
    reg         to_on [0:3];            // what it changes to
    integer     is_period [0:3], is_high [0:3], was_period [0:3], was_high [0:3];
    integer     at [0:3];               // the unit in its period; of the one before in CHANGES
    integer     begun [0:3];            // the unit of time it began in
    integer     seen [0:3];             // units since the change
    reg  [SETTLE-1:0] levels [0:3];
    integer     units = 0, highs = 0;
    reg         loose = 1'b0;           // frames are close behind each other: not judged
    integer     p, low_from, from, u;
    reg         now, want, found, right;
    initial for (p = 0; p < 4; p = p + 1) begin
        state[p] = OFF; at[p] = 0; begun[p] = 0; seen[p] = 0; to_on[p] = 1'b0;
        is_period[p] = 0; is_high[p] = 0; was_period[p] = 0; was_high[p] = 0;
    end
    task fail(input [8*70-1:0] why);
        begin
            $display("FAIL: %0s (frame %0d, %0t)", why, frame, $time);
            $finish;
        end
    endtask

    task settle;                        // of output p
        begin
            // the units that can be the setting's before
            low_from = 0;
            while (low_from < SETTLE && was_period[p] != 0
                   && levels[p][low_from] === ((at[p] + low_from) % was_period[p] < was_high[p])) low_from = low_from + 1;
            if (!to_on[p] || is_high[p] == 0) begin
                right = 1'b1;
                for (u = low_from; u < SETTLE; u = u + 1) if (levels[p][u]) right = 1'b0;
                if (!right) fail("an output is high that is off or has no high time");
                begun[p] = units;       // never seen
                at[p] = 0;
            end else begin
                found = 1'b0;
                for (from = 1; from < SETTLE && !found; from = from + 1) if (levels[p][from] && !levels[p][from - 1]) begin
                    right = 1'b1;
                    for (u = from; u < SETTLE; u = u + 1)
                        if (levels[p][u] !== ((u - from) % is_period[p] < is_high[p])) right = 1'b0;
                    // low before it, back to where the setting before may end
                    u = from - 1;
                    while (u >= 0 && !levels[p][u]) u = u - 1;
                    if (u >= low_from) right = 1'b0;
                    if (right) begin
                        found = 1'b1;
                        begun[p] = units - SETTLE + 1 + from;
                        at[p] = (SETTLE - from) % is_period[p];
                    end
                end
                if (!found) fail("an output did not begin as its frame says");
            end
            state[p] = to_on[p] ? IS : OFF;
        end
    endtask
    task unit;
        begin
            units = units + 1;
            for (p = 0; p < 4; p = p + 1) begin
                now = pins[p];
                if (now === 1'bx || now === 1'bz) fail("a pin is not driven");
                if (now) highs = highs + 1;
                if (!loose) case (state[p])
                    OFF: if (now) fail("an output that is off is high");
                    CHANGES: begin
                        levels[p][seen[p]] = now;
                        seen[p] = seen[p] + 1;
                        if (seen[p] == SETTLE) settle;
                    end
                    IS: begin
                        want = at[p] < is_high[p];
                        if (now !== want) fail(want ? "an output is low in its high time" : "an output is high past its high time");
                        at[p] = at[p] + 1 == is_period[p] ? 0 : at[p] + 1;
                    end
                endcase
            end
        end
    endtask
    always @(posedge clk) #2.5 unit;
    always @(negedge clk) #2.5 unit;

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
    task send(input [25:0] kind, input integer count, input broken);
        integer word_at;
        reg [31:0] value, sum;
        begin
            @(negedge link) request = 1'b1;
            while (!ready) @(negedge link);
            sum = 32'hFFFF_FFFF;
            for (word_at = 0; word_at < count + 2; word_at = word_at + 1) begin
                value = word_at == 0 ? {2'b00, frame[3:0], kind} : word_at <= count ? payload[word_at - 1]
                      : ~sum ^ (broken ? 32'd1 << ($urandom(seed) % 32) : 32'd0);
                sum = crc32_word(sum, value);
                data = value;
                valid = 1'b1;
                @(negedge link);
            end
            valid = 1'b0;
            request = 1'b0;
        end
    endtask

    // what the pins must do once an outputs frame, as `payload` has it, was taken
    task expect_frame;
        integer n, new_period, new_high;
        begin
            for (n = 0; n < 4; n = n + 1) begin
                new_period = payload[1 + 2 * n];
                new_high = payload[2 + 2 * n];
                to_on[n] = payload[0][8 + n];
                if (to_on[n] ? state[n] == OFF || new_period != is_period[n] || new_high != is_high[n] || payload[0][12]
                             : state[n] != OFF) begin
                    was_period[n] = state[n] == OFF ? 0 : is_period[n];
                    was_high[n] = is_high[n];
                    state[n] = CHANGES;
                    seen[n] = 0;
                end
                is_period[n] = new_period;
                is_high[n] = new_high;
            end
        end
    endtask
    task set(input [3:0] which, input with_align);
        begin
            payload[0] = {frame[15:0], 3'd0, with_align, which, 8'd1};
            send(26'd5, 9, 1'b0);
            expect_frame;
        end
    endtask
    task wait_units(input integer count);
        integer from;
        begin
            from = units;
            while (units < from + count) @(units);
        end
    endtask
    task aligned;                       // right after they settled: one unit in which all began
        integer n, one;
        reg together, any;
        begin
            any = 1'b0;
            for (one = units - 2 * SETTLE; one <= units; one = one + 1) begin
                together = 1'b1;
                for (n = 0; n < 4; n = n + 1) if (state[n] == IS && is_high[n] != 0 && is_high[n] != is_period[n]
                    && (one > begun[n] ? one - begun[n] : begun[n] - one) % is_period[n] != 0) together = 1'b0;
                if (together) any = 1'b1;
            end
            if (!any) fail("outputs that were aligned did not begin together");
        end
    endtask
    task all(input integer to_period, input integer to_high);
        integer n;
        for (n = 0; n < 4; n = n + 1) begin
            payload[1 + 2 * n] = to_period;
            payload[2 + 2 * n] = to_high;
        end
    endtask
    // ends a long period early: `to_end` units are left after this clock
    task near_end(input integer to_end);
        integer n;
        begin
            @(posedge clk);
            #1;
            force dut.each[0].left = to_end;
            force dut.each[1].left = to_end;
            force dut.each[2].left = to_end;
            force dut.each[3].left = to_end;
            #1;
            release dut.each[0].left;
            release dut.each[1].left;
            release dut.each[2].left;
            release dut.each[3].left;
            // the pins show it a clock later: the two units of this clock are not judged
            loose = 1'b1;
            @(negedge clk) #3;
            for (n = 0; n < 4; n = n + 1) at[n] = is_period[n] - to_end;
            loose = 1'b0;
        end
    endtask

    integer k, n, taken = 0, others = 0, kind;

    initial begin
        #1;
        // off after load; nothing but an outputs frame that is right switches one on
        wait_units(400);
        for (k = 0; k < 16; k = k + 1) payload[k] = $urandom(seed);
        send(26'd1, 12, 1'b0);                              // a start
        wait_units(200);
        send(26'd2, 1, 1'b0);                               // a stop
        wait_units(200);
        all(10, 5);
        payload[0] = 32'h0000_0F01;
        send(26'd5, 9, 1'b1);                               // a wrong CRC
        wait_units(200);
        payload[0] = 32'h0000_0F02;
        send(26'd5, 9, 1'b0);                               // another version
        wait_units(200);
        payload[0] = 32'h0000_0F01;
        send(26'd5, 8, 1'b0);                               // a word too few
        wait_units(200);
        if (highs != 0 || dut.on_here != 4'd0) fail("an output is on that no frame switched on");

        // the frequencies the stock analyser has, and their ends
        all(10, 5);                                         // 20 MHz
        payload[3] = 60; payload[4] = 30;                   // 3.333 MHz
        payload[5] = 200_000; payload[6] = 100_000;         // 1 kHz
        payload[7] = 200_000_000; payload[8] = 100_000_000; // 1 Hz
        set(4'hF, 1'b1);
        wait_units(SETTLE + 10);
        aligned;
        wait_units(450_000);
        // one changed: the others go on in their phase (the pins are watched)
        payload[1] = 20; payload[2] = 1;
        set(4'hF, 1'b0);
        wait_units(1_000);
        // none, all and one unit high; a period of one unit
        all(10, 0);
        payload[3] = 10; payload[4] = 10;
        payload[5] = 1; payload[6] = 1;
        payload[7] = 1; payload[8] = 0;
        set(4'hF, 1'b0);
        wait_units(1_000);
        // 1 Hz, and the longest period: through the period's end
        all(200_000_000, 100_000_000);
        payload[3] = 200_000_000; payload[4] = 200_000_000;
        payload[5] = 268_435_455; payload[6] = 3;
        payload[7] = 268_435_455; payload[8] = 268_435_454;
        set(4'hF, 1'b1);
        wait_units(SETTLE + 10);
        aligned;
        for (k = 0; k < 6; k = k + 1) begin
            near_end(20 + k);
            wait_units(100);
        end
        near_end(100_000_010);                              // the end of 50 % high
        wait_units(100);
        // off is off at once, and stays off
        set(4'h0, 1'b0);
        wait_units(1_000);

        // at random
        all(10, 5);
        for (frame = 1; frame <= FRAMES; frame = frame + 1) begin
            kind = $urandom(seed) % 8;
            if (kind < 5) begin
                for (n = 0; n < 4; n = n + 1) begin
                    if (is_period[n] != 0) begin
                        payload[1 + 2 * n] = is_period[n];
                        payload[2 + 2 * n] = is_high[n];
                    end
                    if ($urandom(seed) % 3 == 0 || is_period[n] == 0) begin
                        if ($urandom(seed) % 3 != 0 || is_period[n] == 0)
                            payload[1 + 2 * n] = 1 + $urandom(seed) % ($urandom(seed) % 2 == 0 ? 12 : 300);
                        payload[2 + 2 * n] = $urandom(seed) % 5 == 0 ? payload[1 + 2 * n]
                                           : $urandom(seed) % (payload[1 + 2 * n] + 1);
                    end
                end
                set($urandom(seed) % 3 == 0 ? on : $urandom(seed), $urandom(seed) % 6 == 0);
                taken = taken + 1;
                wait_units(SETTLE + 5);
                if (payload[0][12]) aligned;
                wait_units($urandom(seed) % 600);
            end else begin
                // everything else leaves the outputs alone
                for (k = 0; k < 16; k = k + 1) payload[k] = $urandom(seed);
                case ($urandom(seed) % 6)
                    0: send(26'd1, 12, 1'b0);
                    1: send(26'd2, 1, 1'b0);
                    2: send(26'd3, 1, 1'b0);
                    3: begin all(10, 5); payload[0] = 32'h0000_1F01; send(26'd5, 9, 1'b1); end
                    4: begin all(10, 11); payload[0] = 32'h0000_1F01; send(26'd5, 9, 1'b0); end
                    5: begin all(10, 5); payload[0] = 32'h0000_1001; send(26'd5, 8, 1'b0); end
                endcase
                others = others + 1;
                wait_units($urandom(seed) % 200);
            end
        end

        // frames as close as the link lets them come: in the end the last one is in force
        for (frame = 1; frame <= 300; frame = frame + 1) begin
            loose = 1'b1;
            for (k = $urandom(seed) % 3; k >= 0; k = k - 1) begin
                for (n = 0; n < 4; n = n + 1) if (k == 0 || $urandom(seed) % 2 == 0) begin
                    payload[1 + 2 * n] = 2 + $urandom(seed) % 40;
                    payload[2 + 2 * n] = 1 + $urandom(seed) % (payload[1 + 2 * n] - 1);
                end
                payload[0] = {16'd0, 3'd0, $urandom(seed) % 2 == 0, 4'hF, 8'd1};
                send(26'd5, 9, 1'b0);
            end
            wait_units(SETTLE);
            // each is taken up at its next rise
            for (n = 0; n < 4; n = n + 1) begin
                is_period[n] = payload[1 + 2 * n];
                is_high[n] = payload[2 + 2 * n];
                while (pins[n] !== 1'b0) @(units);
                while (pins[n] !== 1'b1) @(units);
                begun[n] = units;
            end
            // from the next unit on in phase with the rises just seen
            for (n = 0; n < 4; n = n + 1) begin
                state[n] = IS;
                at[n] = (units + 1 - begun[n]) % is_period[n];
            end
            loose = 1'b0;
            wait_units(100);
        end

        // a clock that is not good, and good again
        @(negedge clk) clk_good = 1'b0;
        loose = 1'b1;
        wait_units(4);
        for (n = 0; n < 4; n = n + 1) state[n] = OFF;
        loose = 1'b0;
        wait_units(500);
        @(negedge clk) clk_good = 1'b1;
        for (n = 0; n < 4; n = n + 1) begin
            state[n] = CHANGES;
            was_period[n] = 0;
            to_on[n] = 1'b1;
            seen[n] = 0;
        end
        wait_units(SETTLE + 5);
        aligned;
        wait_units(1_000);

        // a change while the one before is being read, closer than the link can send them, so by
        // hand: nothing is high until the outputs begin as the second says
        hand_change = change;
        by_hand = 1'b1;
        for (k = 1; k <= 8; k = k + 1) begin
            loose = 1'b1;
            hand_on = 4'h0;
            hand_change = !hand_change;
            wait_units(SETTLE);
            @(negedge clk);
            hand_on = 4'hF;
            hand_period = 28'd8;
            hand_high = 28'd4;
            hand_change = !hand_change;
            repeat (k) @(negedge clk);
            hand_period = 28'd14 + k;
            hand_high = 28'd9;
            hand_change = !hand_change;
            for (n = 0; n < 4; n = n + 1) begin
                state[n] = CHANGES;
                to_on[n] = 1'b1;
                seen[n] = 0;
                was_period[n] = 0;
                is_period[n] = 14 + k;
                is_high[n] = 9;
            end
            loose = 1'b0;
            wait_units(SETTLE + 100);
        end
        $display("PASS: %0d outputs frames and %0d others at random, %0d units of 5 ns", taken, others, units);
        $finish;
    end
endmodule

`default_nettype wire
