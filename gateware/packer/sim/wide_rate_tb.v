// SPDX-License-Identifier: Apache-2.0
//
// Noise in every clock through rtl/wide_packer.v into the memory's controller
// (../memory/rtl/ddr3_fifo.v) on our model of the memory, while the blocks are read again at READ MB/s:
// 500 MB/s of samples, 512 in plain blocks. Every word must come back, in blocks with the right
// number, first index and checksum, and none may be dropped (check_rate.sh).
//
// The memory holds 2^WORD_BITS words of 16 bytes: 2 MB at 17. It has to hold what is not read: 1 MB in
// 5 ms at 310 MB/s. A memory that is full makes the reader set the pace, and then the figure says
// nothing of the path.
//
// With NARROW = 1 it is the path of the fast design instead: changes_packer, the FIFO of eight
// blocks and the core's gathering at 32 bits of 100 MHz, 400 MB/s. That one must lose words here.

`timescale 1ns / 1ps
`default_nettype none

module wide_rate_tb;
    parameter NARROW = 0;
    parameter WIDTH = 0;            // the blocks' code: 0 for 8 lanes, 1 for 16, 2 for 32, 3 for 4
    parameter READ = 310;           // MB/s
    parameter MICROS = 5000;
    parameter WORD_BITS = 17;
    localparam SAMPLES = WIDTH == 3 ? 8 : WIDTH == 0 ? 4 : WIDTH == 1 ? 2 : 1;      // in a word

    reg clk = 1'b0, clk_logic = 1'b0;
    always #4 clk = !clk;
    always #5.003 clk_logic = !clk_logic;

    real start = 0.0, took = 0.0;
    reg failed = 1'b0;
    task fail(input [8*48-1:0] why, input integer at);
        if (!failed) begin
            failed = 1'b1;
            $display("FAIL: %0s (%0d), %0.1f us after the start", why, at, ($realtime - start) / 1000.0);
            $finish;
        end
    endtask

    // ---- the words, and the path ----
    reg         active = 1'b0, in_valid = 1'b0, rst = 1'b1;
    reg  [31:0] in_word = 32'd0;
    wire [31:0] lost;
    wire        done, idle, valid, ready;
    wire [127:0] row;
    generate if (NARROW == 0) begin : wide
        wide_packer packer (
            .clk(clk), .active(active), .width(WIDTH[1:0]), .fold(2'd0), .in_valid(in_valid),
            .in_word(in_word), .in_cut(1'b0), .in_easy(1'b0), .easy_from(4'd15), .done(done), .lost(lost),
            .clk_out(clk_logic), .restart(1'b0), .out_valid(valid), .out_data(row), .out_ready(ready),
            .out_idle(idle));
    end else begin : narrow
        wire        room, put, here, none;
        wire [31:0] word, came;
        changes_packer packer (
            .clk(clk), .active(active), .width(WIDTH[1:0]), .fold(2'd0), .in_valid(in_valid),
            .in_word(in_word), .in_cut(1'b0), .in_easy(1'b0), .easy_from(4'd15), .out_valid(put),
            .out_word(word), .out_room(room), .done(done), .lost(lost));
        reg  [7:0]  stage_in = 8'd0, stage_out = 8'd0;      // the core's stage of two blocks
        wire [7:0]  staged = stage_in - stage_out;
        wire        take = here && staged != 8'd128;
        block_fifo fifo (
            .clk_w(clk), .w_valid(put), .w_data(word), .w_room(room), .overrun(), .clk_r(clk_logic),
            .r_valid(here), .r_data(came), .r_take(take), .r_empty(none));
        reg  [127:0] stage [0:127];
        reg  [95:0] three = 96'd0;
        reg  [1:0]  gathered = 2'd0;
        reg         offering = 1'b0;                        // a block at a time
        assign      valid = offering;
        assign      row = stage[stage_out[6:0]];
        assign      idle = none && staged == 8'd0;
        always @(posedge clk_logic) begin
            if (take) begin
                gathered <= gathered + 2'd1;
                three <= {came, three[95:32]};
                if (gathered == 2'd3) begin
                    stage[stage_in[6:0]] <= {came, three};
                    stage_in <= stage_in + 8'd1;
                end
            end
            if (valid && ready) begin
                stage_out <= stage_out + 8'd1;
                if (stage_out[5:0] == 6'd63) offering <= 1'b0;
            end else if (staged >= 8'd64) offering <= 1'b1;
        end
    end endgenerate

    // ---- the memory ----
    wire         started, wr_ready, rd_valid, mem_reset_n, cke, cs_n, ras_n, cas_n, we_n, came_back;
    wire [2:0]   bank;
    wire [14:0]  address;
    wire [127:0] rd_data, to_memory, from_memory;
    wire [WORD_BITS:0] used;
    reg          take_row = 1'b0;
    assign       ready = started && wr_ready;
    ddr3_fifo #(.WORD_BITS(WORD_BITS), .RESET_CLOCKS(100), .CKE_CLOCKS(250)) fifo (
        .clk(clk_logic), .rst(rst), .ready(started), .wr_valid(valid && started), .wr_data(row),
        .wr_ready(wr_ready), .rd_data(rd_data), .rd_valid(rd_valid), .rd_ready(take_row), .used(used),
        .mem_reset_n(mem_reset_n), .mem_cke(cke), .mem_cs_n(cs_n), .mem_ras_n(ras_n), .mem_cas_n(cas_n),
        .mem_we_n(we_n), .mem_ba(bank), .mem_a(address), .mem_wrdata(to_memory),
        .mem_rdvalid(came_back), .mem_rddata(from_memory));
    ddr3_model #(.STORE_BITS(WORD_BITS), .READ_LATENCY(6), .RESET_MIN(400), .CKE_MIN(1000)) memory (
        .clk(clk_logic), .reset_n(mem_reset_n), .cke(cke), .cs_n(cs_n), .ras_n(ras_n), .cas_n(cas_n),
        .we_n(we_n), .ba(bank), .a(address), .wrdata(to_memory), .rdvalid(came_back),
        .rddata(from_memory));

    // ---- the reader: the two buffers of a block behind the memory, each filled a row every four
    // clocks as the core does, and sent at READ MB/s; after the capture's end as fast as they fill ----
    real        credit = 0.0;           // bytes that could have gone out by now
    integer     full = 0, filling = 0, wait_row = 0;
    always @(posedge clk_logic) begin
        if (full != 0) credit = credit + READ * 0.010006;
        if (full != 0 && (credit >= 1024.0 || !active)) begin
            credit = active ? credit - 1024.0 : 0.0;
            full = full - 1;
        end
        if (wait_row != 0) wait_row = wait_row - 1;
        if (rd_valid && take_row) begin
            wait_row = 3;
            filling = (filling + 1) % 64;
            if (filling == 0) full = full + 1;
        end
        take_row <= wait_row <= 1 && !(rd_valid && take_row) && full < 2;
    end

    // ---- what comes back ----
    reg  [31:0] went [0:(1 << 20)-1];   // the words that went in, more than the memory holds
    integer     fed = 0, back = 0, blocks = 0, at = 0, lane, bit, payload = 0, last_words = 0, written = 0, taken = 0, peak = 0;
    reg  [31:0] crc, word_now;
    reg         was_last = 1'b0, as_changes = 1'b0;
    always @(posedge clk_logic) begin
        if (valid && ready) written = written + 1;
        if (used > peak) peak = used;
        if (rd_valid && take_row) begin
            taken = taken + 1;
            for (lane = 0; lane < 4; lane = lane + 1) begin
                word_now = rd_data[32*lane +: 32];
                if (at == 0) begin
                    crc = 32'hFFFF_FFFF;
                    was_last = word_now[3];
                    as_changes = word_now[6];
                    if (word_now[31:8] !== 24'h4C5001) fail("not a block's first word", blocks);
                    if (as_changes && !was_last) fail("noise as changes", blocks);
                end else if (at == 1 && word_now !== blocks) fail("a block's number", blocks);
                else if (at == 2 && NARROW == 0 && word_now !== back * SAMPLES) fail("a block's first index", blocks);
                else if (at == 254) begin
                    payload = word_now[7:0];
                    last_words = as_changes ? word_now[25:8] : word_now[31:16] / SAMPLES;
                end
                else if (at == 255 && word_now !== ~crc) fail("a block's checksum", blocks);
                if (at >= 4 && at < 254 && back < fed && !was_last) begin
                    if (NARROW == 0 && word_now !== went[back & 20'hFFFFF]) fail("a word that did not go in", back);
                    back = back + 1;
                end
                crc = crc ^ word_now;
                for (bit = 0; bit < 32; bit = bit + 1) crc = crc[0] ? (crc >> 1) ^ 32'hEDB8_8320 : crc >> 1;
                at = (at + 1) % 256;
            end
            if (at == 0) begin
                if (!was_last && payload != 250) fail("a block that is not full", blocks);
                blocks = blocks + 1;
            end
        end
    end

    integer written_then, taken_then, fed_then, lost_then;
    always @(posedge clk) begin
        if (NARROW == 0 && lost != 32'd0) fail("a word was dropped", fed);
        if (in_valid && active) begin
            went[fed & 20'hFFFFF] = in_word;
            fed = fed + 1;
        end
        in_valid <= active;
        in_word <= $random;
    end
    initial begin
        repeat (20) @(posedge clk_logic);
        rst <= 1'b0;
        wait (started);
        @(posedge clk) active <= 1'b1;
        start = $realtime;
        #(MICROS * 1000.0);
        took = $realtime - start;
        {written_then, taken_then, fed_then, lost_then} = {written, taken, fed, lost};
        $display("SAID: %0.1f MB/s of samples in, %0.1f MB/s into the memory, %0.1f MB/s out of it, %0d of %0d words lost (%0.1f %%), the memory held %0.2f of %0.2f MB",
                 fed_then * 4000.0 / took, written_then * 16000.0 / took, taken_then * 16000.0 / took,
                 lost_then, fed_then, 100.0 * lost_then / fed_then, peak * 16.0e-6, (1 << WORD_BITS) * 16.0e-6);
        if (peak >= (1 << WORD_BITS) - 64) fail("the memory was full", peak);
        if (taken_then * 16000.0 / took < READ * 0.98) fail("not read as fast as asked", taken_then);
        if (lost_then != 0) fail("words were dropped", lost_then);
        @(posedge clk) active <= 1'b0;
        repeat (100) @(posedge clk);
        while (!(done && idle && used == 0) && !failed) @(posedge clk_logic);
        repeat (10) @(posedge clk_logic);
        // the last block is not full, and may be one of changes: its words are counted only
        if (!was_last || back + last_words != fed) fail("words that did not come back", fed - back);
        if (!failed) $display("PASS: %0d words came back in %0d blocks, none lost", fed, blocks);
        $finish;
    end
endmodule

`default_nettype wire
