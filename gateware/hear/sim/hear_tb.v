// SPDX-License-Identifier: Apache-2.0
//
// Runs hear_top against a model of the MCU's HSPI block in both directions. Sending, the model
// does what the block does (firmware/hspi-research.md, section 3.1): it raises its request on
// its 120 MHz clock, waits for our ready, waits 10 periods, then puts out header, payload and
// CRC-32 with valid, changing them where its clock falls, and drops valid for a period or two
// in the middle of some frames. Receiving, it is the stream testbench's model. Each frame that
// comes back must carry the payload that went, and in its free bits whether the CRC was
// right, the number, the length and the low 16 free bits of the frame that went. One frame is
// sent with a wrong CRC on purpose. Ends with "PASS" or stops at the first thing wrong.

`timescale 1ns / 1ps
`default_nettype none

module hear_tb;

    reg mclk = 1'b0;
    always #4.1667 mclk = ~mclk;  // the MCU's clock, 120 MHz
    reg clk = 1'b0;
    always #10 clk = ~clk;

    reg         mcu_request = 1'b0;
    reg         mcu_valid = 1'b0;
    reg         mcu_ready = 1'b0;
    reg         credit = 1'b0;
    reg  [31:0] mcu_out = 32'd0;
    reg         mcu_drive = 1'b0;
    wire [3:0]  to_mcu;
    wire [31:0] mcu_data;
    wire [3:0]  pwm_out;
    assign mcu_data = mcu_drive ? mcu_out : 32'bz;

    hear_top dut (
        .clk_50m(clk),
        .from_mcu({credit, mcu_ready, mcu_valid, mcu_request, mclk}),
        .to_mcu(to_mcu),
        .mcu_data(mcu_data),
        .led_red_n(),
        .led_green_n(),
        .led_blue_n(),
        .pwm_out(pwm_out)
    );

    wire link_clock = to_mcu[0];
    wire request = to_mcu[1];
    wire valid = to_mcu[2];
    wire our_ready = to_mcu[3];

    integer back = 0;      // frames that came back
    integer frames = 0;    // frames sent

    task fail(input [8*90-1:0] why);
        begin
            $display("FAIL at %0t ps, frame %0d: %0s", $time, frames, why);
            $finish;
        end
    endtask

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

    // ---- what went, for the check of what comes back ----
    reg [31:0] sent_words [0:299];
    integer    sent_count;
    reg [25:0] sent_user;
    reg        sent_good;

    // ---- the MCU sends ----
    task send(input integer count, input [25:0] user, input bad, input gaps, input credit_inside);
        integer at, waited;
        reg [31:0] word;
        begin
            @(negedge mclk);
            if (mcu_drive) fail("the model already sends");
            mcu_request = 1'b1;
            waited = 0;
            while (!our_ready) begin
                @(negedge mclk);
                waited = waited + 1;
                if (waited > 1000) fail("no ready for the MCU's frame");
            end
            // a credit while the MCU's frame is under way must wait for its end
            if (credit_inside) credit = ~credit;
            repeat (10) @(negedge mclk);
            crc = 32'hFFFF_FFFF;
            for (at = 0; at < count + 2; at = at + 1) begin
                if (at == 0) word = {2'b00, frames[3:0], user};
                else if (at <= count) begin
                    word = $random;
                    sent_words[at - 1] = word;
                end else word = bad ? ~crc ^ 32'h1 : ~crc;
                if (at <= count) crc_word(word);
                if (gaps && at == 2) begin
                    mcu_valid = 1'b0;
                    mcu_drive = 1'b1;
                    mcu_out = 32'hDEAD_BEEF;  // not valid: must not be taken
                    repeat (2) @(negedge mclk);
                end
                mcu_drive = 1'b1;
                mcu_out = word;
                mcu_valid = 1'b1;
                @(negedge mclk);
            end
            mcu_valid = 1'b0;
            mcu_drive = 1'b0;
            @(negedge mclk);
            mcu_request = 1'b0;
            sent_count = count;
            sent_user = user;
            sent_good = !bad;
            frames = frames + 1;
            repeat (4) @(negedge mclk);
        end
    endtask

    // ---- the MCU receives ----
    integer    since_request = 0;
    integer    count = 0;
    reg        in_frame = 1'b0;
    reg [31:0] words [0:301];
    integer    word;

    always @(posedge link_clock) begin
        if (request) begin
            since_request = since_request + 1;
            if (since_request > 2) mcu_ready <= 1'b1;
        end else begin
            since_request = 0;
            mcu_ready <= 1'b0;
        end
        if (valid) begin
            if (mcu_drive) fail("both ends drive the data lines");
            if (^mcu_data === 1'bx) fail("a word with a line not driven");
            if (count > 300) fail("the frame is too long");
            words[count] = mcu_data;
            count = count + 1;
            in_frame = 1'b1;
        end
        if (!request && in_frame) begin
            if (count != sent_count + 2) fail("the frame back is not as long as the one that went");
            if (words[0][29:26] !== back[3:0]) fail("the number of the frame back is not its count");
            if (words[0][25] !== sent_good) fail("the frame back does not say rightly whether the CRC was right");
            if (words[0][24:21] !== frames[3:0] - 4'd1) fail("the frame back does not have the number that went");
            if (words[0][20:12] !== sent_count[8:0]) fail("the frame back does not have the length that went");
            if (words[0][11:0] !== sent_user[11:0]) fail("the frame back does not have the free bits that went");
            for (word = 1; word <= sent_count; word = word + 1)
                if (words[word] !== sent_words[word - 1]) fail("a payload word came back different");
            crc = 32'hFFFF_FFFF;
            for (word = 0; word <= sent_count; word = word + 1) crc_word(words[word]);
            if (words[sent_count + 1] !== ~crc) fail("the CRC of the frame back is wrong");
            back = back + 1;
            in_frame = 1'b0;
            count = 0;
        end
    end

    always @(negedge clk) if (pwm_out !== 4'b0000) fail("a PWM output is not low");

    task wait_back(input integer target);
        integer clocks;
        begin
            clocks = 0;
            while (back < target && clocks < 40000) begin
                @(negedge mclk);
                clocks = clocks + 1;
            end
            if (back < target) fail("a frame did not come back");
        end
    endtask

    integer round;
    initial begin
        repeat (100) @(negedge mclk);
        // a credit with nothing received: nothing comes until a frame has
        credit = ~credit;
        repeat (500) @(negedge mclk);
        if (back != 0 || request) fail("a frame came back before one went");
        send(3, 26'h12345, 1'b0, 1'b0, 1'b0);
        wait_back(1);
        for (round = 0; round < 20; round = round + 1) begin
            send(1 + (round % 15), {10'd0, round[15:0] ^ 16'hA5A5}, round == 7, round % 3 == 0, 1'b0);
            repeat (round % 4 == 0 ? 0 : 50) @(negedge mclk);
            credit = ~credit;
            wait_back(2 + round);
        end
        // The MCU asks to send while the frame back is going out: it must wait for that
        // frame's end, or both ends would drive the data lines.
        send(14, 26'h00F0F, 1'b0, 1'b0, 1'b0);
        credit = ~credit;
        repeat (30) @(negedge mclk);
        if (!valid) fail("the frame back is not under way, so the test below tests nothing");
        send(6, 26'h00ABC, 1'b0, 1'b0, 1'b0);
        wait_back(22);
        credit = ~credit;
        wait_back(23);
        // A credit while the MCU's frame is under way: the frame back waits for its end.
        send(3, 26'h00333, 1'b0, 1'b0, 1'b0);
        send(7, 26'h00777, 1'b0, 1'b1, 1'b1);
        wait_back(24);
        // A credit with nothing received: nothing comes back.
        credit = ~credit;
        repeat (3000) @(negedge mclk);
        if (back != 24) fail("a frame came back that had not come, or came back twice");
        send(2, 26'h00222, 1'b0, 1'b0, 1'b0);
        wait_back(25);
        // The longest frames the MCU sends, and one just short of them.
        for (round = 0; round < 3; round = round + 1) begin
            send(round == 1 ? 255 : 256, {14'd0, round[11:0] ^ 12'hC3C}, 1'b0, round == 2, 1'b0);
            credit = ~credit;
            wait_back(26 + round);
        end
        repeat (2000) @(negedge mclk);
        if (back != 28) fail("more frames came back than went");
        $display("PASS: %0d frames went and came back", back);
        $finish;
    end

endmodule

`default_nettype wire
