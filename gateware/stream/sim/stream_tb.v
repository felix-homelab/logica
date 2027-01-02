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
// that samples are dropped, then fast again. With the link on the MCU's clock the model then
// sends settings as the MCU's block sends frames (hear_tb.v has the same model): a start with
// a wrong CRC, which must change nothing; a start with another rate and 16 channels while
// frames are owed, after which the count, the frames' numbers and the samples begin again
// (into a second file, +blocks2; a start for 8 channels with both buffers full goes into a
// third, +blocks3); frames asked for in
// the period in which the MCU asks, which must give way; and a stop, after which the block in
// work comes as the last one. Then two captures with a trigger: on a pattern, with 1,000
// samples kept before it and credits so slow that the window overflows and drops (+blocks4),
// and on a falling edge with 2,049 samples asked for before it, which passes over the edge
// at 2,048 that has one too few before it (+blocks5).
// check.sh has the decoder say where each began and where its trigger is. It ends with
// "PASS" or stops at the first thing that is wrong.
//
//   iverilog -g2005 -o stream_tb.vvp gateware/stream/sim/stream_tb.v gateware/stream/rtl/stream_top.v gateware/send/rtl/hspi_sender.v gateware/packer/rtl/packed_encoder.v
//   vvp stream_tb.vvp +blocks=blocks.hex

`timescale 1ns / 1ps
`default_nettype none

// The design under test: stream_top, or one with the same parameters and ports
// (gateware/memory/sim/stream_memory_top.v, the blocks through the memory).
`ifndef STREAM_TOP
`define STREAM_TOP stream_top
`endif

module stream_tb;

    localparam WORDS = 256;
    parameter DIVIDE = 3;   // a sample every 3 clocks: odd, so that samples fall in every phase of the rest
    parameter PAUSE = 20000;  // clocks between the credits of the slow part
    // Clocks before the first credit. Its parity against the link's clock decides whether
    // the packer becomes ready in a clock in which a sample is due; check.sh runs both.
    parameter START = 2000;
    parameter MCU_CLOCK = 1;  // the link on the MCU's clock (120 MHz here) or on the oscillator
    // A block goes out at the latest after 2^FLUSH_BITS clocks: check.sh runs one case with a
    // short time, in which a block must end within it whenever the packer could send one.
    parameter FLUSH_BITS = 16;
    parameter HALF = 0;       // as stream_top; 0: the link at the MCU's clock itself, a word in each period

    reg clk = 1'b0;
    always #10 clk = ~clk;  // 50 MHz
    // The MCU's HSPI clock: 120 MHz, with no relation to the oscillator.
    reg mclk = 1'b0;
    always #4.1667 mclk = ~mclk;

    reg         mcu_ready = 1'b0;
    reg         credit = 1'b0;
    reg         mcu_request = 1'b0;
    reg         mcu_valid = 1'b0;
    reg         mcu_drive = 1'b0;
    reg  [31:0] mcu_out = 32'd0;
    wire [3:0]  to_mcu;
    wire [31:0] mcu_data;
    wire        led_red_n, led_green_n, led_blue_n;
    wire [3:0]  pwm_out;

    `STREAM_TOP #(
        .DIVIDE(DIVIDE),
        .MCU_CLOCK(MCU_CLOCK),
        .TICK_BITS(4),
        .FLUSH_BITS(FLUSH_BITS),
        .SAMPLE_PLL(0),
        .HALF(HALF)
    ) dut (
        .clk_50m(clk),
        .from_mcu({credit, mcu_ready, mcu_valid, mcu_request, mclk}),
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
    wire our_ready = to_mcu[3];
    assign mcu_data = mcu_drive ? mcu_out : 32'bz;

    integer frames = 0;
    // what the design's count has over `frames`: set near its end before the first credit
    reg [24:0] count_base = 25'd0;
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
        // The MCU is the upper end: while it asks to send, it gives our request no ready.
        if (request && (!mcu_request || mcu_ready)) begin
            since_request = since_request + 1;
            if (since_request > 2) mcu_ready <= 1'b1;
        end else begin
            since_request = 0;
            mcu_ready <= 1'b0;
        end

        if (valid) begin
            if (!mcu_ready) fail("valid without the MCU's ready");
            if (mcu_drive) fail("both ends drive the data lines");
            if (^mcu_data === 1'bx) fail("a word with a line not driven");
            if (count > WORDS + 1) fail("the frame is too long");
            words[count] = mcu_data;
            count = count + 1;
            in_frame = 1'b1;
        end else if (!mcu_drive && mcu_data !== 32'bz) begin
            fail("the data lines are driven outside a frame");
        end

        if (!request && in_frame) begin
            if (count != WORDS + 2) fail("the frame does not have a header, 256 payload words and a CRC");
            if (words[0][31:30] !== 2'b00) fail("the two top bits of the header are not 0");
            if (words[0][29:26] !== frames[3:0]) fail("the header's number is not the count of frames so far");
            // bit 25 says a design sent it (no command of the MCU's has it); the count below it may
            // begin at count_base, to go round inside a run
            if (words[0][25] !== 1'b1) fail("a frame of the design's could read as a command");
            if (words[0][24:0] !== (frames[24:0] + count_base)) fail("the header's free bits are not the frame's count");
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

    // ---- the MCU sends: request, our ready, 10 periods, then header, words, CRC ----
    integer mcu_frames = 0;
    // Words 2 to 5 of the MCU's next frame (a start's trigger).
    reg [31:0] extra [2:5];
    initial begin
        extra[2] = 32'd0;
        extra[3] = 32'd0;
        extra[4] = 32'd0;
        extra[5] = 32'd0;
    end

    task mcu_send(input [25:0] user, input [31:0] word0, input [31:0] word1, input integer count,
                  input bad);
        integer at, waited;
        reg [31:0] value;
        reg [31:0] sum;
        begin
            @(negedge mclk);
            // not while it receives one of ours
            while (mcu_ready) @(negedge mclk);
            mcu_request = 1'b1;
            waited = 0;
            while (!our_ready) begin
                @(negedge mclk);
                waited = waited + 1;
                if (waited > 20000) fail("no ready for the MCU's frame");
            end
            repeat (10) @(negedge mclk);
            sum = 32'hFFFF_FFFF;
            for (at = 0; at < count + 2; at = at + 1) begin
                if (at == 0) value = {2'b00, mcu_frames[3:0], user};
                else if (at == 1) value = word0;
                else if (at == 2 && count >= 2) value = word1;
                else if (at <= count) value = (at >= 3 && at <= 6) ? extra[at - 1] : at;
                if (at == count + 1) value = bad ? ~sum ^ 32'h4 : ~sum;
                else begin
                    crc = sum;
                    crc_word(value);
                    sum = crc;
                end
                mcu_drive = 1'b1;
                mcu_out = value;
                mcu_valid = 1'b1;
                @(negedge mclk);
            end
            mcu_valid = 1'b0;
            mcu_drive = 1'b0;
            @(negedge mclk);
            mcu_request = 1'b0;
            mcu_frames = mcu_frames + 1;
            repeat (4) @(negedge mclk);
        end
    endtask

    // The packer in use (the core has one for each width).
    wire        packer_busy = dut.core.width_code == 2'd0 ? dut.core.packers[0].packer.out_busy
                            : dut.core.width_code == 2'd1 ? dut.core.packers[1].packer.out_busy
                            : dut.core.packers[2].packer.out_busy;
    wire [63:0] packer_samples = dut.core.width_code == 2'd0 ? dut.core.packers[0].packer.samples
                               : dut.core.width_code == 2'd1 ? dut.core.packers[1].packer.samples
                               : dut.core.packers[2].packer.samples;
    // Clocks in which the packer held samples and could have ended a block and did not.
    integer waiting_clocks = 0;
    always @(posedge clk) begin
        if (dut.core.out_valid && dut.core.out_ready && dut.core.out_end || !dut.core.running)
            waiting_clocks = 0;
        else if (dut.core.out_ready && !packer_busy && packer_samples != 64'd0)
            waiting_clocks = waiting_clocks + 1;
        if (FLUSH_BITS < 12 && waiting_clocks > (1 << FLUSH_BITS) + 600)
            fail("no block ended for longer than the flush allows");
    end

    // With the memory (gateware/memory/sim/stream_memory_top.v): how many blocks went each way,
    // and that it fits what MEMORY_WAYS allows.
    task ways;
        begin
`ifdef MEMORY_WAYS
            $display("ways: %0d blocks past the memory, %0d through it, %0d of them with a buffer free",
                     dut.straight_blocks, dut.memory_blocks, dut.held_back);
            if (`MEMORY_WAYS == 0 && dut.straight_blocks != 0) fail("a block went past the memory");
            if ((`MEMORY_WAYS == 1 || `MEMORY_WAYS == 3) && dut.straight_blocks == 0)
                fail("no block went past the memory");
            if ((`MEMORY_WAYS == 1 || `MEMORY_WAYS == 3) && dut.memory_blocks == 0)
                fail("no block went through the memory");
            if (`MEMORY_WAYS == 3 && dut.held_back == 0)
                fail("no block found a buffer free while the memory held words, which this run is for");
            if (`MEMORY_WAYS == 2 && dut.memory_blocks != 0) fail("a block went through the memory");
`endif
        end
    endtask

    // A stop at every moment after a start and its first credit, most of them while the start is
    // still being done: nothing may be sampled after it. Then a second start while the first is
    // being done, before and after the first one's credit: the second one's settings hold.
    integer gap;
    integer early_frames;
    task after_early;
        begin
            early_frames = frames;
            out = $fopen("early.hex", "w");
            for (gap = 0; gap < 40; gap = gap + 1) begin
                frames = 0;
                count_base = 25'd0;
                mcu_send(26'd1, 32'd4, 32'd0, 2, 1'b0);
                repeat (gap) @(negedge mclk);
                credit = ~credit;
                repeat (2) @(negedge mclk);
                mcu_send(26'd2, 32'd0, 32'd0, 1, 1'b0);
                repeat (50) @(negedge clk);
                wait (!dut.core.restarting_here);
                repeat (100) @(negedge clk);
                if (dut.core.running) fail("a stop while a start was being done was lost");
                repeat (1000) @(negedge clk);
            end
            for (gap = 0; gap < 2; gap = gap + 1) begin
                frames = 0;
                count_base = 25'd0;
                mcu_send(26'd1, 32'h0100_0005, 32'h0000_0123, 2, 1'b0);
                if (gap == 1) credit = ~credit;
                mcu_send(26'd1, 32'h0200_0003, 32'h0000_0456, 2, 1'b0);
                repeat (200) @(negedge clk);
                wait (!dut.core.restarting_here);
                repeat (100) @(negedge clk);
                if (dut.core.running) fail("the credit before a second start began its sampling");
                credit = ~credit;
                wait_frames(1, 400000);
                if (dut.core.divide !== 24'd3 || dut.core.width_code !== 2'd0 || dut.core.setting !== 32'h0000_0456)
                    fail("a start while another was being done was lost");
                mcu_send(26'd2, 32'd0, 32'd0, 1, 1'b0);
                repeat (2000) @(negedge clk);
                if (dut.core.running) fail("sampling goes on after a stop");
            end
            $fclose(out);
            frames = early_frames;
        end
    endtask

    reg [8*200-1:0] path;
    reg             red_seen = 1'b0;
    always @(negedge clk) if (led_red_n === 1'b0) red_seen = 1'b1;
    integer round;
    integer after_start;
    // Drops told to the packer: each ends a block, so an overflow has to come as few of them.
    integer drops_told = 0;
    always @(posedge clk) if (dut.core.win_drop && dut.core.cmd_ready) drops_told = drops_told + 1;
    integer trigger_frames;

    initial begin
        if (!$value$plusargs("blocks=%s", path)) path = "blocks.hex";
        out = $fopen(path, "w");

        // nothing comes before the first credit
        repeat (START) @(negedge clk);
        if (request || frames != 0) fail("a frame came before a credit");
        if (red_seen) fail("samples were dropped before sampling started");
        // the count goes round after 16 frames: every frame before and after must still be
        // marked as the design's
        dut.core.frames = 25'h1FF_FFF0;
        count_base = 25'h1FF_FFF0;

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
        if (MCU_CLOCK == 0) begin
            ways;
            $display("PASS: %0d frames", frames);
            $finish;
        end

        // A start whose CRC is wrong changes nothing: the next frame has the next count.
        mcu_send(26'd1, 32'd5, 32'h0000_0ABC, 2, 1'b1);
        repeat (2000) @(negedge clk);
        if (dut.core.setting_given) fail("a start with a wrong CRC was taken");
        // Both buffers full and nothing owed, then a start and a credit right behind it: the
        // frame that comes is the new capture's first block, not one of the old (+blocks3).
        repeat (8000) @(negedge clk);
        if (!$value$plusargs("blocks3=%s", path)) path = "blocks3.hex";
        out = $fopen(path, "w");
        mcu_send(26'd1, 32'h0200_0004, 32'h0000_0111, 2, 1'b0);   // 8 channels
        credit = ~credit;
        frames = 0;
        count_base = 25'd0;
        wait_frames(1, 200000);
        if (dut.core.setting !== 32'h0000_0111) fail("the first start's word for the top did not arrive");
        repeat (3) begin
            credit = ~credit;
            repeat (50) @(negedge clk);
        end
        wait_frames(4, 200000);
        $fclose(out);
        if (!$value$plusargs("blocks2=%s", path)) path = "blocks2.hex";
        out = $fopen(path, "w");
        // Frames owed, then a start: what was owed is forgotten, and a credit right behind the
        // start gets a frame of the new capture only. The frames that came before the start
        // are not kept.
        repeat (2000) @(negedge clk);
        repeat (6) begin
            credit = ~credit;
            repeat (20) @(negedge clk);
        end
        mcu_send(26'd1, 32'h0100_0005, 32'h0000_0ABC, 2, 1'b0);   // 16 channels
        credit = ~credit;
        $fclose(out);
        out = $fopen(path, "w");
        frames = 0;
        count_base = 25'd0;
        repeat (3000) @(negedge clk);
        if (!dut.core.setting_given || dut.core.setting !== 32'h0000_0ABC) fail("the start's word for the top did not arrive");
        if (dut.core.divide !== 16'd5) fail("the start's rate did not arrive");
        if (dut.core.width_code !== 2'd1) fail("the start's channels did not arrive");
        red_seen = 1'b0;
        // fast, at the new rate: 20 frames in all, not one more
        for (round = 1; round < 20; round = round + 1) begin
            credit = ~credit;
            repeat (50) @(negedge clk);
        end
        wait_frames(20, 400000);
        if (red_seen) fail("samples were dropped although frames were owed");
        repeat (40000) @(negedge clk);
        if (frames != 20) fail("after the start, more frames came than were asked for");
        // The MCU asks in the period in which ours asks: ours gives way and goes after the
        // MCU's frame, which is of a kind that changes nothing.
        for (round = 0; round < 12; round = round + 1) begin
            credit = ~credit;
            @(posedge request);
            mcu_send(26'd3, round, 32'd0, 1 + round % 3, 1'b0);
            wait_frames(21 + round, 400000);
        end
        // A stop: what is in work comes as the last block, then nothing more.
        mcu_send(26'd2, 32'd0, 32'd0, 1, 1'b0);
        repeat (2000) @(negedge clk);
        if (dut.core.running) fail("sampling goes on after a stop");
        for (round = 0; round < 8; round = round + 1) begin
            credit = ~credit;
            repeat (3000) @(negedge clk);
        end
        repeat (20000) @(negedge clk);
        if (frames < 33) fail("the last block did not come after the stop");
        if (frames > 40) fail("more frames came after the stop than were asked for");
        $fclose(out);
        after_start = frames;

        // A trigger on a pattern: the low 12 bits 0xC00, which sample 3,072 is first; 1,000
        // samples kept before it. Nothing comes before the trigger; after it the credits come
        // so slowly that the window overflows, and its drops have to reach the blocks.
        if (!$value$plusargs("blocks4=%s", path)) path = "blocks4.hex";
        out = $fopen(path, "w");
        frames = 0;
        count_base = 25'd0;
        extra[2] = 32'h0000_0FFF;
        extra[3] = 32'h0000_0C00;
        extra[4] = 32'd0;
        extra[5] = 32'd1000;
        red_seen = 1'b0;
        mcu_send(26'd1, 32'd4, 32'd0, 6, 1'b0);
        drops_told = 0;
        // The times below count from the start's end: with the memory, a start first empties
        // it of blocks the stop before left there, which takes a while when they are many.
        repeat (50) @(negedge clk);
        wait (!dut.core.restarting_here);
        credit = ~credit;
        repeat (4 * 2900) @(negedge clk);
        if (frames != 0) fail("a block came before the trigger");
        if (dut.core.window.fired) fail("the trigger fired early");
        repeat (4 * 400) @(negedge clk);
        if (!dut.core.window.fired) fail("the trigger did not fire");
        if (dut.core.window.trigger_index !== 64'd3072) fail("the trigger fired on another sample than 3,072");
        wait_frames(1, 400000);
        for (round = 1; round < 24; round = round + 1) begin
            credit = ~credit;
            repeat (round < 12 ? 60000 : 300) @(negedge clk);
        end
        wait_frames(24, 400000);
        if (!red_seen) fail("the window did not overflow, which this part is for");
        // With the ring dropping until half of it is free, each overflow is one count (two
        // here); taking a sample whenever a place came free gave six, and at a sample in every
        // clock a drop before nearly every sample.
        if (drops_told > 3) fail("an overflow came as many small drops, each ending a block");
        mcu_send(26'd2, 32'd0, 32'd0, 1, 1'b0);
        repeat (6) begin
            credit = ~credit;
            repeat (3000) @(negedge clk);
        end
        repeat (60000) @(negedge clk);
        $fclose(out);
        trigger_frames = frames;

        // A trigger on a falling edge of line 10, at every 2,048th sample, with 2,049 samples
        // asked for before it: the edge at 2,048 has one too few and is passed over, the one
        // at 4,096 fires and the capture begins at sample 2,047. A sample in every clock.
        if (!$value$plusargs("blocks5=%s", path)) path = "blocks5.hex";
        out = $fopen(path, "w");
        frames = 0;
        count_base = 25'd0;
        extra[2] = 32'h0000_0400;
        extra[3] = 32'd0;
        extra[4] = 32'h0000_0400;
        extra[5] = 32'd2049;
        mcu_send(26'd1, 32'd1, 32'd0, 6, 1'b0);
        for (round = 0; round < 8; round = round + 1) begin
            credit = ~credit;
            repeat (50) @(negedge clk);
        end
        wait_frames(8, 400000);
        if (dut.core.window.trigger_index !== 64'd4096) fail("the edge fired on another sample than 4,096");
        mcu_send(26'd2, 32'd0, 32'd0, 1, 1'b0);
        repeat (4) begin
            credit = ~credit;
            repeat (3000) @(negedge clk);
        end
        repeat (20000) @(negedge clk);
        $fclose(out);
        after_early;
        ways;
        $display("PASS: 82 frames, then %0d after a start, %0d and %0d with a trigger", after_start,
                 trigger_frames, frames);
        $finish;
    end

endmodule

`default_nettype wire
