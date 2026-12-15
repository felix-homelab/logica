// SPDX-License-Identifier: Apache-2.0
//
// Runs stream_top in a simulator against a model of the MCU's block, the same as the send
// design's testbench has (it answers a request with ready, takes a word at every rising edge
// of the link's clock while valid is high, and the request going low ends the frame). Each
// frame is checked as the block would check it: a header, 256 payload words and a CRC-32,
// worked out byte by byte here; the header's number counts from 0 and its free bits hold the
// frame's count. The payload words go to a file, one word in a line, and check.sh hands
// them to the reference decoder, which checks the blocks and every sample in them.
//
// The test asks for frames faster than blocks fill, then one at a time with long pauses, so
// that samples are dropped, then fast again. It ends with "PASS" or stops at the first thing
// that is wrong.
//
//   iverilog -g2005 -o stream_tb.vvp gateware/stream/sim/stream_tb.v gateware/stream/rtl/stream_top.v gateware/send/rtl/hspi_sender.v gateware/packer/rtl/packed_encoder.v
//   vvp stream_tb.vvp +blocks=blocks.hex

`timescale 1ns / 1ps
`default_nettype none

module stream_tb;

    localparam WORDS = 256;
    parameter DIVIDE = 3;   // a sample every 3 clocks: odd, so that samples fall in every phase of the rest
    parameter PAUSE = 20000;  // clocks between the credits of the slow part
    // Clocks before the first credit. Its parity against the link's clock decides whether
    // the packer becomes ready in a clock in which a sample is due; check.sh runs both.
    parameter START = 2000;
    parameter MCU_CLOCK = 1;  // the link on the MCU's clock (120 MHz here) or on the oscillator

    reg clk = 1'b0;
    always #10 clk = ~clk;  // 50 MHz
    // The MCU's HSPI clock: 120 MHz, with no relation to the oscillator.
    reg mclk = 1'b0;
    always #4.1667 mclk = ~mclk;

    reg         mcu_ready = 1'b0;
    reg         credit = 1'b0;
    wire [3:0]  to_mcu;
    wire [31:0] mcu_data;
    wire        led_red_n, led_green_n, led_blue_n;
    wire [3:0]  pwm_out;

    stream_top #(
        .DIVIDE(DIVIDE),
        .MCU_CLOCK(MCU_CLOCK),
        .TICK_BITS(4)
    ) dut (
        .clk_50m(clk),
        .from_mcu({credit, mcu_ready, 2'b01, mclk}),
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

    integer frames = 0;
    integer out;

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
    integer    since_request = 0;
    integer    count = 0;
    reg        in_frame = 1'b0;
    reg [31:0] words [0:WORDS + 1];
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
            if (!mcu_ready) fail("valid without the MCU's ready");
            if (^mcu_data === 1'bx) fail("a word with a line not driven");
            if (count > WORDS + 1) fail("the frame is too long");
            words[count] = mcu_data;
            count = count + 1;
            in_frame = 1'b1;
        end else if (mcu_data !== 32'bz) begin
            fail("the data lines are driven outside a frame");
        end

        if (!request && in_frame) begin
            if (count != WORDS + 2) fail("the frame does not have a header, 256 payload words and a CRC");
            if (words[0][31:30] !== 2'b00) fail("the two top bits of the header are not 0");
            if (words[0][29:26] !== frames[3:0]) fail("the header's number is not the count of frames so far");
            if (words[0][25:0] !== frames[25:0]) fail("the header's free bits are not the frame's count");
            crc = 32'hFFFF_FFFF;
            for (word = 0; word < WORDS + 1; word = word + 1) crc_word(words[word]);
            if (words[WORDS + 1] !== ~crc) fail("the CRC is wrong");
            for (word = 1; word <= WORDS; word = word + 1) $fdisplay(out, "%08x", words[word]);
            frames = frames + 1;
            in_frame = 1'b0;
            count = 0;
        end
    end

    always @(negedge clk) begin
        if (pwm_out !== 4'b0000) fail("a PWM output is not low");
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

    reg [8*200-1:0] path;
    reg             red_seen = 1'b0;
    always @(negedge clk) if (led_red_n === 1'b0) red_seen = 1'b1;
    integer round;

    initial begin
        if (!$value$plusargs("blocks=%s", path)) path = "blocks.hex";
        out = $fopen(path, "w");

        // nothing comes before the first credit
        repeat (START) @(negedge clk);
        if (request || frames != 0) fail("a frame came before a credit");
        if (red_seen) fail("samples were dropped before sampling started");

        // fast: 40 credits, one every 50 clocks, so frames are owed and go as blocks fill
        for (round = 0; round < 40; round = round + 1) begin
            credit = ~credit;
            repeat (50) @(negedge clk);
        end
        wait_frames(40, 200000);
        // slow: one at a time, with pauses of 20,000 clocks, in which 5,000 samples are due
        for (round = 0; round < 12; round = round + 1) begin
            repeat (PAUSE) @(negedge clk);
            credit = ~credit;
            wait_frames(41 + round, 20000 + PAUSE);
        end
        if (!red_seen) fail("no sample was dropped, which the slow part is there to cause");
        // fast again
        for (round = 0; round < 30; round = round + 1) begin
            credit = ~credit;
            repeat (50) @(negedge clk);
        end
        wait_frames(82, 200000);
        repeat (5000) @(negedge clk);
        if (frames != 82) fail("more frames came than were asked for");
        $fclose(out);
        $display("PASS: %0d frames", frames);
        $finish;
    end

endmodule

`default_nettype wire
