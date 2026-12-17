// SPDX-License-Identifier: Apache-2.0
//
// Checks packed_encoder against the reference encoder: the samples and commands in ops.hex
// go in, and every word that comes out must be the next word of blocks.hex. Both files are
// written by the reference (README.md). Samples come with pauses and the blocks are taken
// with pauses, both from a pseudo-random row, so that waiting on either side is tried. It
// ends with "PASS" or stops at the first thing that is wrong.
//
// A line of ops.hex is a kind (0 sample, 1 drop, 2 finish, 3 flush, 4 skip, 5 trigger, f the
// end) and 64 bits. A flush followed by a sample is now and then offered with it in the same
// cycle, as the stream design does; both must then be taken at once. With DOUBLE the encoder gives two words in a cycle, and both are checked.

`timescale 1ns / 1ps
`default_nettype none

module packed_encoder_tb;

    parameter WIDTH = 16;
    parameter DOUBLE = 0;
    localparam STEP = DOUBLE != 0 ? 2 : 1;
    parameter MAX_OPS = 2000000;
    parameter MAX_WORDS = 2000000;

    reg clk = 1'b0;
    always #5 clk = ~clk;

    reg [67:0] ops [0:MAX_OPS-1];
    reg [31:0] expected [0:MAX_WORDS-1];
    reg [1023:0] ops_file;
    reg [1023:0] blocks_file;

    reg              rst = 1'b1;
    reg              in_valid = 1'b0;
    reg [WIDTH-1:0]  in_sample = {WIDTH{1'b0}};
    reg              finish = 1'b0;
    reg              drop = 1'b0;
    reg              flush = 1'b0;
    reg              skip = 1'b0;
    reg              trigger = 1'b0;
    reg [63:0]       drop_count = 64'd0;
    reg              out_ready = 1'b0;
    wire             in_ready;
    wire             cmd_ready;
    wire             out_valid;
    wire [32*STEP-1:0] out_word;
    wire             out_end;

    packed_encoder #(
        .WIDTH(WIDTH),
        .DOUBLE(DOUBLE)
    ) dut (
        .clk(clk),
        .rst(rst),
        .in_valid(in_valid),
        .in_sample(in_sample),
        .in_ready(in_ready),
        .finish(finish),
        .drop(drop),
        .flush(flush),
        .skip(skip),
        .trigger(trigger),
        .drop_count(drop_count),
        .cmd_ready(cmd_ready),
        .out_valid(out_valid),
        .out_word(out_word),
        .out_end(out_end),
        .out_ready(out_ready)
    );

    reg [31:0] chance = 32'h1234_5678;
    always @(posedge clk) chance <= {chance[30:0], chance[31] ^ chance[21] ^ chance[1] ^ chance[0]};

    integer op = 0;
    integer words = 0;
    integer total = 0;
    reg     driven = 1'b0;  // an op is on the lines and has not been taken yet
    reg     paired = 1'b0;  // a flush and the sample after it are on the lines together
    reg     done = 1'b0;

    // The words that come out.
    integer k;
    always @(posedge clk) begin
        out_ready <= chance[3] | chance[7];
        if (!rst && out_valid && out_ready) begin
            if (words + STEP > total) begin
                $display("FAIL: word %0d came, and the reference has only %0d", words, total);
                $finish;
            end
            for (k = 0; k < STEP; k = k + 1) begin
                if (out_word[32*k +: 32] !== expected[words + k]) begin
                    $display("FAIL: word %0d (block %0d, word %0d) is %08x, the reference has %08x",
                             words + k, (words + k) / 256, (words + k) % 256, out_word[32*k +: 32],
                             expected[words + k]);
                    $finish;
                end
            end
            if (out_end !== ((words % 256) == 256 - STEP)) begin
                $display("FAIL: the end mark is wrong at word %0d", words);
                $finish;
            end
            words = words + STEP;
        end
    end

    // Whether what is on the lines was taken at this clock edge: looked at on the edge itself,
    // before the encoder's state has moved on.
    reg taken = 1'b0;
    always @(posedge clk) begin
        if (paired && (in_valid && in_ready) != (flush && cmd_ready)) begin
            $display("FAIL: of a flush and a sample offered together only one was taken, op %0d", op);
            $finish;
        end
        taken = (in_valid && in_ready) || ((finish || drop || flush || skip || trigger) && cmd_ready);
    end

    // The samples and commands that go in, changed on the falling edge.
    always @(negedge clk) begin
        if (!rst && !done) begin
            if (driven && taken) begin
                driven = 1'b0;
                op = op + (paired ? 2 : 1);
                paired = 1'b0;
            end
            if (!driven) begin
                in_valid = 1'b0;
                finish = 1'b0;
                drop = 1'b0;
                flush = 1'b0;
                skip = 1'b0;
                trigger = 1'b0;
                if (ops[op][67:64] == 4'hF) begin
                    done = 1'b1;
                end else if (chance[11:9] != 3'd0) begin
                    driven = 1'b1;
                    case (ops[op][67:64])
                        4'h0: begin
                            in_valid = 1'b1;
                            in_sample = ops[op][WIDTH-1:0];
                        end
                        4'h1: begin
                            drop = 1'b1;
                            drop_count = ops[op][63:0];
                        end
                        4'h2: finish = 1'b1;
                        4'h3: begin
                            flush = 1'b1;
                            if (ops[op + 1][67:64] == 4'h0 && chance[13]) begin
                                paired = 1'b1;
                                in_valid = 1'b1;
                                in_sample = ops[op + 1][WIDTH-1:0];
                            end
                        end
                        4'h4: begin
                            skip = 1'b1;
                            drop_count = ops[op][63:0];
                        end
                        4'h5: trigger = 1'b1;
                        default: begin
                            $display("FAIL: ops.hex has a kind nothing knows at line %0d", op);
                            $finish;
                        end
                    endcase
                end
            end
        end
    end

    integer wait_cycles;
    integer pairs_taken = 0;
    always @(posedge clk) if (paired && flush && cmd_ready && in_valid && in_ready) pairs_taken = pairs_taken + 1;
    initial begin
        if (!$value$plusargs("ops=%s", ops_file) || !$value$plusargs("blocks=%s", blocks_file)) begin
            $display("FAIL: +ops=<file> and +blocks=<file> are needed");
            $finish;
        end
        if (!$value$plusargs("total=%d", total)) begin
            $display("FAIL: +total=<words in blocks.hex> is needed");
            $finish;
        end
        $readmemh(ops_file, ops);
        $readmemh(blocks_file, expected);
        repeat (4) @(posedge clk);
        rst = 1'b0;
        wait (done);
        // what is still being sent
        wait_cycles = 0;
        while (words < total && wait_cycles < 5000) begin
            @(posedge clk);
            wait_cycles = wait_cycles + 1;
        end
        repeat (600) @(posedge clk);
        if (words != total) begin
            $display("FAIL: %0d words came, the reference has %0d", words, total);
            $finish;
        end
        $display("PASS: %0d samples and commands in (%0d flushes with a sample), %0d blocks out, as the reference",
                 op, pairs_taken, total / 256);
        $finish;
    end

endmodule

`default_nettype wire
