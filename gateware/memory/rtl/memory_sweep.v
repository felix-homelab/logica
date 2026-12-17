// SPDX-License-Identifier: Apache-2.0
//
// The bench's sweep of the PHY's read settings (README.md, "The bench design"): once the
// memory has started, for each setting it writes 32 words through the FIFO, reads them back,
// and reports which of the 16 data pins gave back every one of their bits. The report is a
// word the stream core samples, so the host reads the sweep as a capture.
//
// Settings, outermost first: the direction the delays are moved in (the facts do not say which
// way DIRECTION counts), the delay (0 to 120 in steps of 8, all pins alike), the read latency
// (0 to 15 clocks) and the slot a burst begins at (0 to 8). A sweep begins with the word
// FACE_nnnn (nnnn: the sweeps so far), then each setting's word:
//
//   31:29 101   28 direction   27:24 latency   23:20 slot   19:16 delay / 8   15:0 pin n good
//
// The written words come from a count that runs on across settings, so that every pin carries
// changing bits in every beat.

`default_nettype none

module memory_sweep #(
    parameter WORDS = 32
) (
    input  wire         clk,
    input  wire         started,        // the FIFO's ready

    output reg          wr_valid = 1'b0,
    output wire [127:0] wr_data,
    input  wire         wr_ready,
    input  wire [127:0] rd_data,
    input  wire         rd_valid,
    output reg          rd_ready = 1'b0,
    input  wire [25:0]  used,

    output reg  [3:0]   read_shift = 4'd0,
    output reg  [3:0]   read_latency = 4'd0,
    output reg  [15:0]  delay_move = 16'd0,
    output reg          delay_up = 1'b1,
    output reg          delay_load_n = 1'b1,

    output reg  [31:0]  report = 32'd0
);

    // every pin gets changing bits in every beat, without arithmetic on the path to the pins
    // Beat b's 16 bits: the count's low half turned left by 2b, its high half and a constant
    // of the beat's on top. So pin p sees bits p, p - 2, ... p - 14 of the count in its 8
    // beats, at least two of which change from one word to the next among any 32, and a
    // burst taken a slot or a word off cannot look right (README.md, "The long test").
    function [127:0] word_of(input [31:0] n);
        integer b;
        reg [31:0] twice;
        begin
            twice = {n[15:0], n[15:0]};
            for (b = 0; b < 8; b = b + 1)
                word_of[16*b +: 16] = (twice >> (16 - 2*b)) ^ n[31:16] ^ beat_constant(b);
        end
    endfunction

    function [15:0] beat_constant(input integer b);
        case (b)
            0: beat_constant = 16'h0000;
            1: beat_constant = 16'hFFFF;
            2: beat_constant = 16'h5A5A;
            3: beat_constant = 16'hA5A5;
            4: beat_constant = 16'h3C3C;
            5: beat_constant = 16'hC3C3;
            6: beat_constant = 16'h0FF0;
            default: beat_constant = 16'hF00F;
        endcase
    endfunction

    reg [31:0] next_in = 0, next_out = 0;
    assign wr_data = word_of(next_in);

    // which pins gave back all their bits of a word
    function [15:0] good_pins(input [127:0] got, input [127:0] want);
        integer pin, beat;
        begin
            good_pins = 16'hFFFF;
            for (pin = 0; pin < 16; pin = pin + 1)
                for (beat = 0; beat < 8; beat = beat + 1)
                    if (got[16*beat + pin] != want[16*beat + pin]) good_pins[pin] = 1'b0;
        end
    endfunction

    localparam S_WAIT = 3'd0, S_LOAD = 3'd1, S_MOVE = 3'd2, S_WRITE = 3'd3, S_READ = 3'd4,
               S_SETTLE = 3'd5, S_REPORT = 3'd6;
    reg [2:0]  state = S_WAIT;
    reg        direction = 1'b0;
    reg [3:0]  delay = 4'd0;
    reg [6:0]  moves = 7'd0;
    reg [7:0]  count = 8'd0;
    reg [15:0] good = 16'hFFFF;
    reg [15:0] sweeps = 16'd0;
    reg [7:0]  settle = 8'd0;

    always @(posedge clk) begin
        delay_move <= 16'd0;
        delay_load_n <= 1'b1;
        if (wr_valid && wr_ready) next_in <= next_in + 1;
        if (rd_valid && rd_ready) begin
            next_out <= next_out + 1;
            good <= good & good_pins(rd_data, word_of(next_out));
        end
        case (state)
            S_WAIT: if (started) begin
                report <= {16'hFACE, sweeps};
                state <= S_LOAD;
            end
            S_LOAD: begin                       // every delay back to 0, then moved
                delay_load_n <= 1'b0;
                delay_up <= !direction;
                moves <= {delay, 3'b000};
                count <= 8'd4;
                state <= S_MOVE;
            end
            S_MOVE: begin                       // a pulse every other clock
                if (count != 0) count <= count - 1'b1;
                else if (moves == 0) begin
                    count <= 8'd0;
                    good <= 16'hFFFF;
                    state <= S_WRITE;
                end else begin
                    delay_move <= 16'hFFFF;
                    moves <= moves - 1'b1;
                    count <= 8'd1;
                end
            end
            S_WRITE: begin
                wr_valid <= 1'b1;
                if (wr_valid && wr_ready) begin
                    if (count == WORDS - 1) begin
                        wr_valid <= 1'b0;
                        count <= 8'd0;
                        state <= S_READ;
                    end else count <= count + 1'b1;
                end
            end
            S_READ: begin
                rd_ready <= 1'b1;
                if (used == 0 && !(rd_valid && rd_ready)) begin
                    rd_ready <= 1'b0;
                    settle <= 8'd40;
                    state <= S_SETTLE;
                end
            end
            S_SETTLE: begin                     // reads still on their way come back
                if (settle != 0) settle <= settle - 1'b1;
                else state <= S_REPORT;
            end
            default: begin                      // report, then the next setting
                report <= {3'b101, direction, read_latency, read_shift, delay, good};
                good <= 16'hFFFF;
                state <= S_WRITE;
                if (read_shift != 4'd8) read_shift <= read_shift + 1'b1;
                else begin
                    read_shift <= 4'd0;
                    read_latency <= read_latency + 1'b1;
                    if (read_latency == 4'd15) begin
                        delay <= delay + 1'b1;
                        state <= S_LOAD;
                        if (delay == 4'd15) begin
                            direction <= !direction;
                            if (direction) begin
                                sweeps <= sweeps + 1'b1;
                                state <= S_WAIT;
                            end
                        end
                    end
                end
            end
        endcase
    end

endmodule

`default_nettype wire
