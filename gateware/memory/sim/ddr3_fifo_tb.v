// SPDX-License-Identifier: Apache-2.0
//
// The DDR3 FIFO (rtl/ddr3_fifo.v) against our model of the memory (ddr3_model.v), which fails
// on any broken rule of the memory's. Words are a counter, written with gaps and taken with
// gaps that a seed chooses, and every word taken must be the next one. In four parts:
//   1. both sides at full speed: how many words a clock go through, at least 0.8 together
//   2. writing only, until the FIFO is full: it must take exactly its size, then no more
//   3. reading only, until it is empty: every word back, in order
//   4. both sides with random gaps, for long enough that the FIFO goes round its memory many
//      times and the memory is refreshed hundreds of times
// It prints PASS and the numbers, or FAIL and why.

`timescale 1ns / 1ps
`default_nettype none

module ddr3_fifo_tb;
    parameter WORD_BITS = 14;           // 16,384 words: 16 rows of 8 banks
    parameter SEED = 1;
    parameter READ_LATENCY = 6;

    reg clk = 1'b0;
    always #5 clk = !clk;               // 10 ns here; the model counts memory clocks itself

    reg rst = 1'b1;
    wire ready;
    reg wr_valid = 1'b0;
    reg [127:0] wr_data = 128'd0;
    wire wr_ready;
    wire [127:0] rd_data;
    wire rd_valid;
    reg rd_ready = 1'b0;
    wire [WORD_BITS:0] used;

    wire reset_n, cke, cs_n, ras_n, cas_n, we_n, rdvalid;
    wire [2:0] ba;
    wire [14:0] a;
    wire [127:0] wrdata, rddata;

    ddr3_fifo #(.WORD_BITS(WORD_BITS)) dut (
        .clk(clk), .rst(rst), .ready(ready),
        .wr_valid(wr_valid), .wr_data(wr_data), .wr_ready(wr_ready),
        .rd_data(rd_data), .rd_valid(rd_valid), .rd_ready(rd_ready), .used(used),
        .mem_reset_n(reset_n), .mem_cke(cke), .mem_cs_n(cs_n), .mem_ras_n(ras_n),
        .mem_cas_n(cas_n), .mem_we_n(we_n), .mem_ba(ba), .mem_a(a), .mem_wrdata(wrdata),
        .mem_rdvalid(rdvalid), .mem_rddata(rddata)
    );

    ddr3_model #(.STORE_BITS(WORD_BITS), .READ_LATENCY(READ_LATENCY)) memory (
        .clk(clk), .reset_n(reset_n), .cke(cke), .cs_n(cs_n), .ras_n(ras_n), .cas_n(cas_n),
        .we_n(we_n), .ba(ba), .a(a), .wrdata(wrdata), .rdvalid(rdvalid), .rddata(rddata)
    );

    // a word from its number: every bit of the burst different, so that a swapped or shifted
    // part of it shows
    function [127:0] word_of(input [31:0] n);
        word_of = {n ^ 32'hA5A5_0000, ~n, n * 32'd2654435761, n};
    endfunction

    integer seed = SEED;
    reg [31:0] next_in = 0;             // the number of the next word to write
    reg [31:0] next_out = 0;            // and of the next one to take
    integer write_chance = 100;         // in percent, each clock
    integer read_chance = 0;

    always @(posedge clk) begin
        // the count as it was before this clock's words
        if (used !== next_in - next_out) begin
            $display("FAIL: the FIFO says it holds %0d words, not %0d", used, next_in - next_out);
            $finish;
        end
        if (wr_valid && wr_ready) next_in = next_in + 1;
        if (rd_valid && rd_ready) begin
            if (rd_data !== word_of(next_out)) begin
                $display("FAIL: word %0d came back as %h, not %h", next_out, rd_data, word_of(next_out));
                $finish;
            end
            next_out = next_out + 1;
        end
        wr_valid <= ($unsigned($random(seed)) % 100) < write_chance;
        wr_data <= word_of(next_in);
        rd_ready <= ($unsigned($random(seed)) % 100) < read_chance;
    end

    integer clocks, start_in, start_out, longest, quiet;
    initial begin
        repeat (10) @(posedge clk);
        rst <= 1'b0;
        clocks = 0;
        while (!ready) begin
            @(posedge clk);
            clocks = clocks + 1;
            if (clocks > 100000) begin
                $display("FAIL: not started after %0d clocks", clocks);
                $finish;
            end
        end
        $display("started after %0d clocks of the logic", clocks);

        // 1. both at full speed
        write_chance = 100;
        read_chance = 100;
        repeat (2000) @(posedge clk);
        start_in = next_in;
        start_out = next_out;
        repeat (20000) @(posedge clk);
        $display("both sides at full speed: %0d words in and %0d out in 20,000 clocks",
                 next_in - start_in, next_out - start_out);
        // writing and reading share the memory's bus: one word a clock together at most
        if (next_in - start_in + next_out - start_out < 16000) begin
            $display("FAIL: under 0.8 of a word a clock together");
            $finish;
        end

        // 2. writing only, until full
        read_chance = 0;
        quiet = 0;
        while (quiet < 2000) begin
            @(posedge clk);
            quiet = (wr_valid && wr_ready) ? 0 : quiet + 1;
        end
        if (used !== (1 << WORD_BITS) || next_in - next_out !== (1 << WORD_BITS)) begin
            $display("FAIL: it stopped taking words at %0d, not at its size %0d", used, 1 << WORD_BITS);
            $finish;
        end
        $display("full at %0d words", used);

        // 3. reading only, until empty
        write_chance = 0;
        read_chance = 100;
        clocks = 0;
        while (used != 0) begin
            @(posedge clk);
            clocks = clocks + 1;
            if (clocks > 200000) begin
                $display("FAIL: %0d words never came back", used);
                $finish;
            end
        end
        $display("emptied in %0d clocks", clocks);

        // 4. random gaps on both sides, long
        write_chance = 60;
        read_chance = 70;
        start_in = next_in;
        longest = 0;
        repeat (40) begin
            repeat (10000) @(posedge clk);
            if (used > longest) longest = used;
            // now and then the reader stops for a while, as the link does
            read_chance = 0;
            repeat (($unsigned($random(seed)) % 8000)) @(posedge clk);
            if (used > longest) longest = used;
            read_chance = 70;
        end
        write_chance = 0;
        read_chance = 100;
        clocks = 0;
        while (used != 0 && clocks < 200000) begin
            @(posedge clk);
            clocks = clocks + 1;
        end
        if (used != 0 || next_out != next_in) begin
            $display("FAIL: %0d words left at the end", used);
            $finish;
        end
        $display("PASS: %0d words through, every one in order; at most %0d held; %0d refreshes",
                 next_out, longest, memory.refreshes);
        $finish;
    end
endmodule

`default_nettype wire
