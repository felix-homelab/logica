// SPDX-License-Identifier: Apache-2.0
//
// Sends the blocks of a packer's slots 128 bits a clock, on the memory's clock: a block is 64 rows of
// four words, the first word in the low bits (README.md, "128 bits a clock"). wide_packer.v has the
// slots' RAMs and what crosses between the clocks.
//
// A row takes six clocks through here: the RAMs are read, the row is put together (row 0 is the
// header, row r the payload's words 4r - 4 to 4r - 1, row 63 ends with word 254 and the checksum), the
// checksum is worked out in two steps, and the row goes into a queue of 16. A row is asked for only
// while at most 7 are in the queue: 7 more can be on their way.
//
// The checksum over 128 bits a clock: it is linear, so what a row's four words add to it is one sum
// of bits (`added`), and what becomes of the checksum so far is another over 32 bits only, the one that
// has to be done within a clock (`crc`). The words are taken one place late: a row's sum is over the
// last word of the row before and the first three of its own. So in row 63, whose last word is the
// checksum, it is over exactly the words before it. In front of the header goes `BEFORE`, the word
// that makes the checksum's start, all ones, out of 0.
//
// A slot is free once its last row has been read. After a capture's last block the next block is
// number 0 and in slot 0, as the packer begins each capture.

`default_nettype none

module wide_sender #(
    parameter SLOT_BITS = 2         // 2^SLOT_BITS slots of a block
) (
    input  wire        clk,
    input  wire        restart,     // high: blocks are taken and dropped, also the one being sent
    // the slots' RAMs: the payload's row asked for, as it came and as changes, a clock later
    output reg  [SLOT_BITS-1:0] slot = {SLOT_BITS{1'b0}},
    output wire [5:0]  row,
    input  wire [127:0] plain,
    input  wire [127:0] changes,
    input  wire [(1<<SLOT_BITS)-1:0] made,      // on the packer's clock: turns when a slot is whole
    output reg  [(1<<SLOT_BITS)-1:0] sent = {(1<<SLOT_BITS){1'b0}}, // turns when it is free again
    input  wire [100*(1<<SLOT_BITS)-1:0] about, // changes_blocks.v's; stands still while a slot is whole
    input  wire [1:0]  code,
    output wire        out_valid,
    output wire [127:0] out_data,
    input  wire        out_ready,
    output reg         idle = 1'b1  // no slot is whole, and nothing is on its way or in the queue
);

    localparam SLOTS = 1 << SLOT_BITS;
    integer i;

    // ---- the slot that is due, and the row of its block ----
    reg  [SLOTS-1:0] made_met = {SLOTS{1'b0}}, made_seen = {SLOTS{1'b0}};
    reg         due = 1'b0;             // the slot is whole
    reg  [99:0] block = 100'd0;         // what `about` says of it
    reg         busy = 1'b0;
    reg         room = 1'b0;
    reg  [5:0]  at = 6'd0;              // the row of the block
    reg  [31:0] number = 32'd0;
    wire        reads = busy && room;
    wire        turn = restart ? due : reads && at == 6'd63;    // the slot is done with
    wire        last = block[65];
    wire [7:0]  used = block[75:68];    // the words of the payload
    assign      row = at - 6'd1;
    always @(posedge clk) begin
        made_met <= made;
        made_seen <= made_met;
        due <= (made_seen[slot] ^ sent[slot]) && !turn;
        block <= about[100*slot +: 100];
        if (restart || turn) busy <= 1'b0;
        else if (due) busy <= 1'b1;
        if (!busy) at <= 6'd0;
        else if (reads) at <= at + 6'd1;
        if (turn) sent[slot] <= !sent[slot];
        if (turn) begin
            slot <= last ? {SLOT_BITS{1'b0}} : slot + 1'b1;
            number <= last ? 32'd0 : number + 32'd1;
        end
    end

    // ---- a: the RAMs' words are here ----
    reg         a_valid = 1'b0, a_first = 1'b0, a_second = 1'b0, a_last = 1'b0;
    reg  [3:0]  a_there = 4'd0;         // which of the four are the block's
    reg  [127:0] a_row;
    always @* begin
        for (i = 0; i < 4; i = i + 1)
            a_row[32*i +: 32] = !a_there[i] ? 32'd0
                              : block[64] || a_second && i == 0 ? plain[32*i +: 32] : changes[32*i +: 32];
        if (a_last) a_row[127:64] = {32'd0, block[99:68]};
        if (a_first) a_row = {block[63:0], number, 16'h4C50, 8'd1, 1'b0, !block[64], block[67:65], 1'b0, code};
    end

    // ---- b, c, d, e: the row, and its checksum (above) ----
    function [31:0] crc32_row(input [127:0] words);
        integer k, bit;
        begin
            crc32_row = 32'd0;
            for (k = 0; k < 4; k = k + 1) begin
                crc32_row = crc32_row ^ words[32*k +: 32];  // the bytes go in lowest first, as do their bits
                for (bit = 0; bit < 32; bit = bit + 1)
                    crc32_row = crc32_row[0] ? (crc32_row >> 1) ^ 32'hEDB8_8320 : crc32_row >> 1;
            end
        end
    endfunction
    function [31:0] crc32_back(input [31:0] value);         // the word that makes `value` out of 0
        integer bit;
        begin
            crc32_back = value;
            for (bit = 0; bit < 32; bit = bit + 1)
                crc32_back = crc32_back[31] ? (crc32_back ^ 32'hEDB8_8320) << 1 | 32'd1 : crc32_back << 1;
        end
    endfunction
    localparam [31:0] BEFORE = crc32_back(32'hFFFF_FFFF);
    reg         b_valid = 1'b0, c_valid = 1'b0, d_valid = 1'b0, e_valid = 1'b0;
    reg         b_first = 1'b0, c_first = 1'b0, b_last = 1'b0, c_last = 1'b0, d_last = 1'b0;
    reg  [127:0] b_row = 128'd0, c_row = 128'd0, d_row = 128'd0, e_row = 128'd0;
    reg  [31:0] b_before = 32'd0;       // the last word of the row before
    reg  [31:0] added = 32'd0, crc = 32'd0;
    always @(posedge clk) begin
        a_valid <= reads && !restart;
        a_first <= at == 6'd0;
        a_second <= at == 6'd1;
        a_last <= at == 6'd63;
        for (i = 0; i < 4; i = i + 1) a_there[i] <= {row, i[1:0]} < used;
        b_valid <= a_valid && !restart;
        b_first <= a_first;
        b_last <= a_last;
        b_row <= a_row;
        c_valid <= b_valid && !restart;
        c_first <= b_first;
        c_last <= b_last;
        c_row <= b_row;
        if (b_valid) b_before <= b_row[127:96];
        added <= crc32_row({b_row[95:0], b_first ? BEFORE : b_before});
        d_valid <= c_valid && !restart;
        d_last <= c_last;
        d_row <= c_row;
        if (c_valid) crc <= crc32_row({96'd0, c_first ? 32'd0 : crc}) ^ added;
        e_valid <= d_valid && !restart;
        e_row <= {d_last ? ~crc : d_row[127:96], d_row[95:0]};
    end

    // ---- the queue ----
    reg  [127:0] queue [0:15];
    reg  [3:0]  queue_in = 4'd0, queue_out = 4'd0;
    reg  [4:0]  queued = 5'd0;
    wire        takes = out_valid && out_ready;
    assign      out_valid = queued != 5'd0;
    assign      out_data = queue[queue_out];
    always @(posedge clk) begin
        if (e_valid) queue[queue_in] <= e_row;
        if (e_valid) queue_in <= queue_in + 4'd1;
        if (takes) queue_out <= queue_out + 4'd1;
        queued <= queued + {4'd0, e_valid} - {4'd0, takes};
        room <= queued <= 5'd7;
        if (restart) begin
            queue_in <= 4'd0;
            queue_out <= 4'd0;
            queued <= 5'd0;
        end
        idle <= made_seen == sent && !busy && !a_valid && !b_valid && !c_valid && !d_valid && !e_valid
                && queued == 5'd0;
    end

endmodule

`default_nettype wire
