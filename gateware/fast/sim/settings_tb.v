// SPDX-License-Identifier: Apache-2.0
//
// The settings frames on their own (rtl/fast_settings.v), behind the receiver of the design
// (gateware/hear/rtl/hspi_receiver.v): FRAMES frames at random, about half of them with one thing
// wrong (the CRC, the version, a word too few, a value nobody takes, free bits nobody knows),
// some with words too many, with pauses between the words. Before and after each frame everything
// in force (the status words, the trigger table read back on a clock of its own, the outputs, the
// light) must be what the rule written out below says; while a frame comes nothing may move.
//
// The frames and what the design said are also written to +log=<file>, which
// `cargo run -p logica-fnirsi-dla-protocol --example settings_check -- <file>` reads with the
// protocol crate's own readers (check.sh). TAKES = 0: a build without the trigger, the outputs and the
// light; their frames are then refused.
//
// After the log, with a trigger: a table that comes while a capture runs is refused, and the status
// has the trigger's state and level as they were at the last describe frame, whatever they do since.

`default_nettype none
`timescale 1ns / 1ps

module settings_tb;
    parameter FRAMES = 3000;
    parameter [2:0] TAKES = 3'b111;

    reg clk = 1'b0;                     // the link's, 120 MHz
    always #4.167 clk = !clk;
    reg table_clk = 1'b0;               // the reader's, 125 MHz
    always #4 table_clk = !table_clk;

    reg         request = 1'b0;
    reg         valid = 1'b0;
    reg  [31:0] data = 32'd0;
    wire        ready, put, done, good;
    wire [6:0]  put_at;
    wire [31:0] put_word;
    wire [25:0] user;
    wire [10:0] words;
    hspi_receiver #(.KEEP_BITS(7)) receiver (
        .clk(clk), .allow(1'b1), .busy(), .mcu_request(request), .mcu_valid(valid), .mcu_data(data),
        .ready(ready), .put(put), .put_at(put_at), .put_word(put_word), .done(done), .good(good),
        .number(), .user(user), .words(words));

    wire [32*6-1:0] status;
    reg  [6:0]  table_at = 7'd0;
    wire [31:0] table_word;
    wire        table_bank, table_given, outputs_new, outputs_align, light_given;
    reg         table_held = 1'b0;
    reg  [1:0]  trigger_state = 2'd0;
    reg  [4:0]  trigger_level = 5'd0;
    wire [3:0]  outputs_on;
    wire [111:0] outputs_period, outputs_high;
    wire [1:0]  light;
    fast_settings #(.TRIGGER(TAKES[0]), .OUTPUTS(TAKES[1]), .LIGHT(TAKES[2])) dut (
        .clk(clk), .put(put), .put_at(put_at), .put_word(put_word), .done(done), .good(good),
        .user(user), .words(words), .status(status),
        .table_clk(table_clk), .table_at(table_at), .table_word(table_word), .table_bank(table_bank),
        .table_given(table_given), .table_held(table_held), .trigger_state(trigger_state),
        .trigger_level(trigger_level ^ (trigger_level >> 1)),
        .outputs_new(outputs_new), .outputs_align(outputs_align), .outputs_on(outputs_on),
        .outputs_period(outputs_period), .outputs_high(outputs_high),
        .light(light), .light_given(light_given));

    integer seed = 1;
    integer frame = 0;
    integer tables = 0, outputs = 0;    // taken
    task fail(input [8*70-1:0] why);
        begin
            $display("FAIL: %0s (frame %0d)", why, frame);
            $finish;
        end
    endtask

    // ---- what must be in force ----
    reg  [15:0] start_nonce = 16'd0, table_nonce = 16'd0, outputs_nonce = 16'd0;
    reg  [31:0] refused = 32'd0;
    reg  [3:0]  on = 4'd0;
    reg         align = 1'b0;
    reg  [111:0] period = 112'd0, high = 112'd0;
    reg         turned = 1'b0;          // `outputs_new`
    reg  [1:0]  state = 2'd0;
    reg         given = 1'b0;
    reg  [31:0] table_here [0:68];
    integer     table_words = 0;        // 0 before a table was taken
    wire [31:0] w1 = {table_nonce, start_nonce};
    wire [31:0] w2 = {12'd0, on, outputs_nonce};
    reg  [31:0] w3 = 32'd0;             // the trigger at the last describe
    wire [32*6-1:0] expected = {32'h4453_0000 ^ w1 ^ w2 ^ w3 ^ refused, refused, w3, w2, w1, 32'h4453_0000};
    wire        as_expected = status === expected && outputs_new === turned && outputs_align === align
                              && outputs_on === on && outputs_period === period && outputs_high === high
                              && light === state && light_given === given
                              && table_given === (table_words != 0);
    // nothing moves but in the few clocks after a frame's end
    reg         settling = 1'b0;
    always @(negedge clk) if (!settling && !as_expected) fail("what is in force is not what the frames say");

    // ---- a frame: `count` words of `payload`, the CRC wrong with `broken` ----
    reg  [31:0] payload [0:255];
    function [31:0] crc32_word(input [31:0] before, input [31:0] value);
        integer bit_at;
        begin
            crc32_word = before ^ value;
            for (bit_at = 0; bit_at < 32; bit_at = bit_at + 1)
                crc32_word = crc32_word[0] ? (crc32_word >> 1) ^ 32'hEDB8_8320 : crc32_word >> 1;
        end
    endfunction
    task send(input [25:0] kind, input integer count, input broken);
        integer at;
        reg [31:0] value, sum;
        begin
            @(negedge clk) request = 1'b1;
            while (!ready) @(negedge clk);
            repeat ($urandom(seed) % 4) @(negedge clk);
            sum = 32'hFFFF_FFFF;
            for (at = 0; at < count + 2; at = at + 1) begin
                value = at == 0 ? {2'b00, frame[3:0], kind} : at <= count ? payload[at - 1]
                      : ~sum ^ (broken ? 32'd1 << ($urandom(seed) % 32) : 32'd0);
                sum = crc32_word(sum, value);
                data = value;
                valid = 1'b1;
                @(negedge clk);
                if ($urandom(seed) % 16 == 0) begin
                    valid = 1'b0;
                    data = $urandom(seed);
                    repeat (1 + $urandom(seed) % 3) @(negedge clk);
                end
            end
            valid = 1'b0;
            settling = 1'b1;
            request = 1'b0;
        end
    endtask

    // the CRC of a frame, and whether it reads as eight conditions
    function [31:0] crc_of(input [25:0] kind, input integer count);
        integer word_at;
        begin
            crc_of = crc32_word(32'hFFFF_FFFF, {2'b00, frame[3:0], kind});
            for (word_at = 0; word_at < count; word_at = word_at + 1) crc_of = crc32_word(crc_of, payload[word_at]);
            crc_of = ~crc_of;
        end
    endfunction
    function codes(input [31:0] value);
        integer code_at;
        begin
            codes = 1'b1;
            for (code_at = 0; code_at < 8; code_at = code_at + 1) if (value[4 * code_at +: 4] > 4'd5) codes = 1'b0;
        end
    endfunction

    // ---- the rule: whether a frame is taken, and what it sets ----
    task judge(input [25:0] kind, input integer count, input broken);
        integer levels, at, input_at;
        reg right;
        begin
            right = !broken;
            levels = payload[0][15:8];
            case (kind)
                26'd1: if (right) start_nonce = count >= 12 ? payload[11][31:16] : 16'd0;
                26'd2, 26'd3: ;
                26'd4: begin
                    if (!TAKES[0] || count < 1 || payload[0][7:0] != 8'd1 || levels < 1 || levels > 16) right = 1'b0;
                    else if (count < 5 + 4 * levels) right = 1'b0;
                    else for (at = 0; at < levels; at = at + 1) begin
                        if (payload[1 + at / 4][8 * (at % 4) +: 8] == 8'd0) right = 1'b0;
                        for (input_at = 0; input_at < 32; input_at = input_at + 1)
                            if (payload[5 + 4 * at + input_at / 8][4 * (input_at % 8) +: 4] > 4'd5) right = 1'b0;
                    end
                    if (right) begin
                        table_nonce = payload[0][31:16];
                        table_words = 5 + 4 * levels;
                        for (at = 0; at < table_words; at = at + 1) table_here[at] = payload[at];
                    end
                end
                26'd5: begin
                    if (!TAKES[1] || count < 9 || payload[0][7:0] != 8'd1) right = 1'b0;
                    else for (at = 0; at < 4; at = at + 1)
                        if (payload[1 + 2 * at] >= 32'h1000_0000 || payload[2 + 2 * at] > payload[1 + 2 * at]
                            || payload[0][8 + at] && payload[1 + 2 * at] == 32'd0) right = 1'b0;
                    if (right) begin
                        outputs_nonce = payload[0][31:16];
                        on = payload[0][11:8];
                        align = payload[0][12];
                        turned = !turned;
                        for (at = 0; at < 4; at = at + 1) begin
                            period[28 * at +: 28] = payload[1 + 2 * at];
                            high[28 * at +: 28] = payload[2 + 2 * at];
                        end
                    end
                end
                26'd6: begin
                    if (!TAKES[2] || count < 1 || payload[0][7:0] != 8'd1 || payload[0][11:8] > 4'd3) right = 1'b0;
                    if (right) begin
                        state = payload[0][9:8];
                        given = 1'b1;
                    end
                end
                default: right = 1'b0;
            endcase
            if (!right) refused = refused + 32'd1;
            if (right && kind == 26'd4) tables = tables + 1;
            if (right && kind == 26'd5) outputs = outputs + 1;
        end
    endtask

    integer log, at, count, levels, wrong, place;
    reg [25:0] kind;
    reg        broken;
    reg [8*200-1:0] path;

    initial begin
        if (!$value$plusargs("log=%s", path)) path = "settings.log";
        log = $fopen(path, "w");
        repeat (5) @(negedge clk);
        for (frame = 0; frame < FRAMES; frame = frame + 1) begin
            // a frame as it should be
            for (at = 0; at < 256; at = at + 1) payload[at] = $urandom(seed);
            case ($urandom(seed) % 10)
                0: kind = 26'd1;
                1, 2, 3, 4: kind = 26'd4;
                5, 6, 7: kind = 26'd5;
                8: kind = 26'd6;
                default: kind = 26'd2 + $urandom(seed) % 2;
            endcase
            levels = 1 + $urandom(seed) % 16;
            count = kind == 26'd1 ? 9 + $urandom(seed) % 5 : kind == 26'd4 ? 5 + 4 * levels : kind == 26'd5 ? 9 : 1;
            if (kind >= 26'd4) payload[0][7:0] = 8'd1;
            if (kind == 26'd4) begin
                payload[0][15:8] = levels;
                for (at = 0; at < levels; at = at + 1)
                    if (payload[1 + at / 4][8 * (at % 4) +: 8] == 8'd0) payload[1 + at / 4][8 * (at % 4)] = 1'b1;
                for (at = levels; at < 16; at = at + 1) payload[1 + at / 4][8 * (at % 4) +: 8] = 8'd0;
                for (at = 0; at < 8 * 4 * levels; at = at + 1)
                    payload[5 + at / 8][4 * (at % 8) +: 4] = $urandom(seed) % 6;
            end
            if (kind == 26'd5) for (at = 0; at < 4; at = at + 1) begin
                // short periods, the longest, and an output that is off with nothing set
                payload[1 + 2 * at] = $urandom(seed) % 4 == 0 ? 32'h0FFF_FFFF : 1 + $urandom(seed) % 1000;
                payload[2 + 2 * at] = $urandom(seed) % 4 == 0 ? payload[1 + 2 * at]
                                    : {1'b0, payload[2 + 2 * at][30:0]} % (payload[1 + 2 * at] + 1);
                if (!payload[0][8 + at] && $urandom(seed) % 2 == 0) begin
                    payload[1 + 2 * at] = 32'd0;
                    payload[2 + 2 * at] = 32'd0;
                end
            end
            if (kind == 26'd6) payload[0][11:8] = $urandom(seed) % 4;
            broken = 1'b0;
            // words too many, some more than the receiver has places for
            if ($urandom(seed) % 8 == 0) count = count + 1 + $urandom(seed) % ($urandom(seed) % 4 == 0 ? 150 : 5);
            // and one thing wrong
            wrong = $urandom(seed) % 16;
            place = $urandom(seed) % 4;
            case (wrong)
                0: broken = 1'b1;
                1: payload[0][7:0] = $urandom(seed) % 3 == 0 ? 8'd0 : 8'd2;
                2: count = count - 1;
                3: count = $urandom(seed) % (count + 1);
                4: kind = $urandom(seed) % 2 == 0 ? 26'd7 + $urandom(seed) % 3 : kind | 26'd1 << (3 + $urandom(seed) % 23);
                5: if (kind == 26'd4) payload[0][15:8] = $urandom(seed) % 2 == 0 ? 8'd0 : 8'd17 + $urandom(seed) % 32;
                   else if (kind == 26'd6) payload[0][11:8] = 4 + $urandom(seed) % 12;
                   else if (kind == 26'd5) payload[1 + 2 * place] = 32'h1000_0000;
                6: if (kind == 26'd4) payload[1 + (levels - 1) / 4][8 * ((levels - 1) % 4) +: 8] = 8'd0;
                   else if (kind == 26'd5) payload[2 + 2 * place] = payload[1 + 2 * place] + 1;
                7: if (kind == 26'd4) payload[4 + 4 * levels][4 * ($urandom(seed) % 8) +: 4] = 6 + $urandom(seed) % 10;
                   else if (kind == 26'd5) begin
                       payload[0][8 + place] = 1'b1;
                       payload[1 + 2 * place] = 32'd0;
                       payload[2 + 2 * place] = 32'd0;
                   end
                default: ;
            endcase
            // now and then a table a word short whose CRC, which comes at the missing word's place,
            // would pass for it: only the count of words can tell
            if (frame % 500 == 499) begin
                kind = 26'd4;
                count = 8;
                broken = 1'b0;
                payload[0] = 32'h0000_0101;
                payload[1] = 32'd1;
                for (at = 2; at < 8; at = at + 1) payload[at] = 32'd0;
                while (!codes(crc_of(kind, count))) payload[0][31:16] = payload[0][31:16] + 16'd1;
            end
            // the same for an outputs frame: its CRC would pass for the last high time
            if (frame % 500 == 399) begin
                kind = 26'd5;
                count = 8;
                broken = 1'b0;
                payload[0] = 32'h0000_0F01;
                for (at = 1; at < 8; at = at + 1) payload[at] = at % 2 == 1 ? 32'h0FFF_FFFF : 32'd7;
                while (crc_of(kind, count) > 32'h0FFF_FFFF) payload[0][31:16] = payload[0][31:16] + 16'd1;
            end
            // and a table that is right but for a level too many
            if (frame % 500 == 249) begin
                kind = 26'd4;
                count = 5 + 4 * 17;
                broken = 1'b0;
                payload[0] = 32'h0000_1101;
                for (at = 1; at < count; at = at + 1) payload[at] = at < 5 ? 32'h0101_0101 : 32'd0;
            end
            send(kind, count, broken);
            judge(kind, count, broken);
            repeat (12) @(negedge clk);
            settling = 1'b0;
            @(negedge clk);
            // the table in force, on the reader's clock
            for (at = 0; at < table_words; at = at + 1) begin
                @(negedge table_clk) table_at = at;
                @(negedge table_clk);
                if (table_word !== table_here[at]) fail("the trigger table in force is not the last one taken");
            end
            $fwrite(log, "frame %0d %0d", kind, !broken);
            for (at = 0; at < count; at = at + 1) $fwrite(log, " %08x", payload[at]);
            $fwrite(log, "\nstatus");
            for (at = 0; at < 6; at = at + 1) $fwrite(log, " %08x", status[32 * at +: 32]);
            $fwrite(log, "\ntable");
            for (at = 0; at < table_words; at = at + 1) $fwrite(log, " %08x", table_here[at]);
            $fwrite(log, "\noutputs %0d %0d", outputs_on, outputs_align);
            for (at = 0; at < 4; at = at + 1)
                $fwrite(log, " %07x %07x", outputs_period[28 * at +: 28], outputs_high[28 * at +: 28]);
            $fwrite(log, "\nlight %0d %0d\n", light_given, light);
        end
        $fclose(log);
        // the trigger's own (above)
        if (TAKES[0]) for (place = 0; place < 40; place = place + 1) begin
            trigger_state = place < 17 ? 2'd1 : $urandom(seed) % 3;
            trigger_level = place < 17 ? place : $urandom(seed) % 17;
            repeat (6) @(negedge clk);
            payload[0] = 32'd0;
            send(26'd3, 1, 1'b0);
            w3 = {19'd0, trigger_level, 6'd0, trigger_state};
            repeat (12) @(negedge clk);
            settling = 1'b0;
            trigger_state = $urandom(seed) % 3;
            trigger_level = $urandom(seed) % 17;
            table_held = place % 2 == 0;
            repeat (6) @(negedge clk);
            payload[0] = {$urandom(seed)} << 16 | 32'h0000_0101;
            payload[1] = 32'd1 + place;
            for (at = 5; at < 9; at = at + 1) payload[at] = 32'h2222_2223;
            send(26'd4, 9, 1'b0);
            if (table_held) refused = refused + 1; else judge(26'd4, 9, 1'b0);
            repeat (12) @(negedge clk);
            settling = 1'b0;
            @(negedge clk);
            for (at = 0; at < table_words; at = at + 1) begin
                @(negedge table_clk) table_at = at;
                @(negedge table_clk);
                if (table_word !== table_here[at]) fail("a table came into force while a capture ran, or none after");
            end
            table_held = 1'b0;
        end
        if (TAKES == 3'b111 && (tables < FRAMES / 8 || outputs < FRAMES / 8 || refused < FRAMES / 5))
            fail("too few frames taken or refused for a check");
        $display("PASS: %0d frames: %0d trigger tables and %0d outputs frames taken, %0d frames refused",
                 FRAMES, tables, outputs, refused);
        $finish;
    end
endmodule

`default_nettype wire
