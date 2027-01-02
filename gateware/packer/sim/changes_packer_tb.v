// SPDX-License-Identifier: Apache-2.0
//
// Drives rtl/changes_packer.v with the words of `changes_vectors` (an example of the protocol
// crate; check_changes.sh) and compares every word that comes out with the blocks the reference made
// of them. The words come at the clocks the file says, so no word may be dropped.
//
// With ROOM = 1 the FIFO has no room for stretches, so that words are dropped. The blocks are then
// others: what went in, with the dropped words marked, and what came out are written to
// `+went=<file>` and `+came=<file>` for `changes_check`, which tells the reference the same drops.
//
// With WIDE = 1 the same for rtl/wide_packer.v, whose blocks come 128 bits a clock on a clock of
// 100 MHz that drifts against the packer's; they are taken with pauses. With RESTART = 1 as well a
// capture of other words, dropped by a restart at any place, goes before each capture: nothing of it
// may be left in the next.

`timescale 1ns / 1ps
`default_nettype none

module changes_packer_tb;
    parameter WIDTH = 0;            // the blocks' code: 0 for 8 lanes, 1 for 16, 2 for 32, 3 for 4
    parameter FOLD = 0;
    parameter ROOM = 0;
    parameter WIDE = 0;
    parameter RESTART = 0;
    parameter FLUSH_BITS = 12;
    parameter PLAIN_FROM = 1920;    // groups: 128 times the packer's `easy_from`
    localparam [3:0] EASY_FROM = PLAIN_FROM / 128;
    localparam OPS = 1 << 19, WORDS = 1 << 19;

    reg clk = 1'b0;
    always #4 clk = !clk;

    reg         active = 1'b0, in_valid = 1'b0, in_cut = 1'b0, in_easy = 1'b0, out_room = 1'b1;
    reg  [31:0] in_word = 32'd0;
    wire        done;
    wire [31:0] lost;

    // what comes out: one word a clock, or four
    reg         out_clk = 1'b0;
    always #(WIDE != 0 ? 5.003 : 4) out_clk = !out_clk;
    wire [3:0]   out_valid;
    wire [127:0] out_words_now;
    reg         restart = 1'b0, pause = 1'b0;
    wire        idle;
    generate if (WIDE != 0) begin : wide
        wire valid;
        assign out_valid = {4{valid && out_room && !pause}};
        wide_packer #(.FLUSH_BITS(FLUSH_BITS)) packer (
            .clk(clk), .active(active), .width(WIDTH[1:0]), .fold(FOLD[1:0]), .in_valid(in_valid),
            .in_word(in_word), .in_cut(in_cut), .in_easy(in_easy), .easy_from(EASY_FROM), .done(done), .lost(lost),
            .clk_out(out_clk), .restart(restart), .out_valid(valid), .out_data(out_words_now),
            .out_ready(out_room && !pause), .out_idle(idle));
        always @(posedge out_clk) pause <= restart || ($random & 7) == 0;    // (a restart drops rows, nobody takes them)
    end else begin : narrow
        assign out_valid[3:1] = 3'd0;
        assign out_words_now[127:32] = 96'd0;
        assign idle = 1'b1;
        changes_packer #(.FLUSH_BITS(FLUSH_BITS)) packer (
            .clk(clk), .active(active), .width(WIDTH[1:0]), .fold(FOLD[1:0]), .in_valid(in_valid),
            .in_word(in_word), .in_cut(in_cut), .in_easy(in_easy), .easy_from(EASY_FROM), .out_valid(out_valid[0]),
            .out_word(out_words_now[31:0]), .out_room(out_room), .done(done), .lost(lost));
    end endgenerate

    reg [51:0] ops [0:OPS-1];           // kind, clocks, word
    reg [31:0] blocks [0:WORDS-1];
    reg [1023:0] ops_name, blocks_name, went_name, came_name;
    integer went, came;
    integer out_words = 0;
    reg failed = 1'b0;
    task fail(input [8*40-1:0] why, input integer at);
        if (!failed) begin
            failed = 1'b1;
            $display("FAIL: %0s (word %0d of block %0d; %0d)", why, out_words % 256, out_words / 256, at);
            $finish;
        end
    endtask
    reg     other = 1'b0;               // the capture that goes before is under way
    integer lane;
    always @(posedge out_clk) if (!other) for (lane = 0; lane < 4; lane = lane + 1) if (out_valid[lane]) begin
        if (ROOM != 0) $fwrite(came, "%h\n", out_words_now[32*lane +: 32]);
        else if (out_words_now[32*lane +: 32] !== blocks[out_words]) fail("a word is not the reference's", out_words);
        out_words = out_words + 1;
    end

    // which words were dropped: `lost` says so four clocks after the word came
    reg [3:0]  late = 4'd0;
    reg [31:0] lost_was = 32'd0;
    integer    at = 0, late_at [0:3];
    integer    dropped = 0;
    always @(posedge clk) begin
        late <= {late[2:0], in_valid && active};
        late_at[0] <= at;
        late_at[1] <= late_at[0];
        late_at[2] <= late_at[1];
        late_at[3] <= late_at[2];
        lost_was <= lost;
        if (lost != lost_was && !other) begin
            if (!late[3]) fail("a drop without a word", at);
            else ops[late_at[3]][51:48] = 4'd4;
            dropped = dropped + 1;
        end
    end

    integer room_left = 0;
    always @(posedge out_clk) if (ROOM != 0) begin
        if (room_left == 0) begin
            out_room <= !out_room;
            room_left = out_room ? ($random & 2047) + 500 : ($random & 4095) + 10;
        end else room_left = room_left - 1;
    end

    integer next = 0, words = 0, captures = 0, waited, n;

    // a capture of other words, to be dropped at any place: in a block's words, between two, with the
    // slots full, after its end
    integer    lost_before = 0;         // words it dropped for want of a slot
    task other_capture;
        integer left, was;
        begin
            other <= 1'b1;
            was = lost;
            active <= 1'b1;
            repeat (3) @(posedge clk);
            for (left = $random & 4095; left != 0; left = left - 1) begin
                in_valid <= 1'b1;
                in_word <= left[9] ? in_word : $random;
                @(posedge clk);
            end
            in_valid <= 1'b0;
            if ($random & 1) begin
                active <= 1'b0;
                repeat ($random & 511) @(posedge clk);
            end
            @(posedge out_clk) restart <= 1'b1;
            repeat (3) @(posedge out_clk);
            active <= 1'b0;
            repeat (40) @(posedge out_clk);
            waited = 0;
            while (!(done && idle) && !failed) begin
                @(posedge out_clk);
                waited = waited + 1;
                if (waited == 2000) fail("the restart does not end", captures);
            end
            restart <= 1'b0;
            @(posedge clk);
            other <= 1'b0;
            lost_before = lost_before + lost - was;
            repeat (3) @(posedge clk);
        end
    endtask

    initial begin
        if (!$value$plusargs("ops=%s", ops_name)) ops_name = "ops.hex";
        if (!$value$plusargs("blocks=%s", blocks_name)) blocks_name = "blocks.hex";
        if (!$value$plusargs("went=%s", went_name)) went_name = "went.hex";
        if (!$value$plusargs("came=%s", came_name)) came_name = "came.hex";
        for (n = 0; n < WORDS; n = n + 1) blocks[n] = 32'hxxxx_xxxx;
        $readmemh(ops_name, ops);
        $readmemh(blocks_name, blocks);
        if (ROOM != 0) came = $fopen(came_name, "w");
        repeat (5) @(posedge clk);
        while (ops[next][51:48] != 4'hF && !failed) begin
            case (ops[next][51:48])
                4'd2: begin
                    if (RESTART != 0) other_capture;
                    active <= 1'b1;
                    captures = captures + 1;
                    repeat (3) @(posedge clk);
                end
                4'd3: begin
                    active <= 1'b0;
                    waited = 0;
                    repeat (3) @(posedge clk);
                    while (!(done && idle) && !failed) begin
                        @(posedge clk);
                        waited = waited + 1;
                        if (waited == 20000) fail("the capture does not end", captures);
                    end
                end
                default: begin
                    if (ops[next][47:32] != 16'd0) repeat (ops[next][47:32]) @(posedge clk);
                    at <= next;
                    in_valid <= 1'b1;
                    in_word <= ops[next][31:0];
                    in_cut <= ops[next][48];
                    in_easy <= ops[next][51];
                    words = words + 1;
                    @(posedge clk);
                    in_valid <= 1'b0;
                end
            endcase
            next = next + 1;
        end
        repeat (10) @(posedge clk);
        if (ROOM == 0 && lost != lost_before) fail("a word dropped with time for it", lost);
        if (ROOM == 0 && blocks[out_words] !== 32'hxxxx_xxxx) fail("not all of the blocks came", out_words);
        if (ROOM != 0 && dropped == 0) fail("nothing was dropped", 0);
        if (words == 0 || out_words == 0) fail("nothing went in", 0);
        if (ROOM != 0) begin
            went = $fopen(went_name, "w");
            for (n = 0; n <= next; n = n + 1) $fwrite(went, "%h\n", ops[n]);
            $fclose(went);
            $fclose(came);
        end
        if (!failed) $display("PASS: %0d captures, %0d words in, %0d dropped, %0d blocks out",
                              captures, words, dropped, out_words / 256);
        $finish;
    end
endmodule

`default_nettype wire
