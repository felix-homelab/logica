// SPDX-License-Identifier: Apache-2.0
//
// A FIFO of 128-bit words in the board's DDR3 (gateware/memory/README.md): words written are
// read back in the same order. This is the controller: it starts the memory, refreshes it,
// opens and closes rows, and turns the FIFO's writes and reads into the memory's commands. The
// pins are the PHY's (not here): it takes one command in each clock of the logic, which runs at
// a quarter of the memory's clock, and a burst of 8 on 16 data lines is the 128 bits of one
// word, written with its command and read back a fixed time later.
//
// A wait of n clocks is loaded as n - 1: the counter reaches 0 a clock before the command that
// waits for it may go. Timings are in clocks of the logic, each 4 of the memory's, for DDR3-800 (400 MHz, CL 6,
// CWL 5) and a 4 Gbit part; every command goes in the first of the four memory clocks, so a
// spacing of n clocks here is 4n of the memory's. sim/ddr3_model.v checks each rule in the
// memory's own clocks.
//
// Words go to consecutive bursts: 128 bursts of 8 fill a row's 1,024 columns, then the next
// bank, then the next row, so that the FIFO's writing and reading walk the banks one after the
// other. A row stays open until a word of another row of its bank is due or the memory is
// refreshed. Writes and reads take turns in runs of up to RUN words, which keeps the turns
// between them, which cost time, rare.

`timescale 1ns / 1ps
`default_nettype none

module ddr3_fifo #(
    parameter WORD_BITS = 25,           // the FIFO holds 2^WORD_BITS words (all 512 MB: 25)
    parameter RESET_CLOCKS = 20000,     // RESET# low: 200 us
    parameter CKE_CLOCKS = 50000,       // then CKE low: 500 us
    parameter REFRESH_CLOCKS = 780,     // a refresh every 7.8 us
    parameter RUN = 32,                 // words in a run of writes or reads
    parameter QUEUE_BITS = 4,           // words read and not yet taken: 2^QUEUE_BITS
    // the memory's termination of writes (MR1 A9, A6, A2): 0 off, 15'h0004 60 ohms,
    // 15'h0040 120 ohms, 15'h0044 40 ohms; the PHY raises ODT around each write. Without it the
    // upper byte loses words; with 60 ohms none in 7.76 billion (README.md, "Then the strobe
    // sweep")
    parameter [14:0] RTT_NOM = 15'h0004
) (
    input  wire         clk,
    input  wire         rst,
    output reg          ready = 1'b0,   // started: words may be written

    input  wire         wr_valid,
    input  wire [127:0] wr_data,
    output wire         wr_ready,
    output wire [127:0] rd_data,
    output wire         rd_valid,
    input  wire         rd_ready,
    output wire [WORD_BITS:0] used,     // words written and not yet taken

    // to the PHY: one command a clock, write data with its command, read data later
    output reg          mem_reset_n = 1'b0,
    output reg          mem_cke = 1'b0,
    output reg          mem_cs_n = 1'b1,
    output reg          mem_ras_n = 1'b1,
    output reg          mem_cas_n = 1'b1,
    output reg          mem_we_n = 1'b1,
    output reg  [2:0]   mem_ba = 3'd0,
    output reg  [14:0]  mem_a = 15'd0,
    output reg  [127:0] mem_wrdata = 128'd0,
    input  wire         mem_rdvalid,
    input  wire [127:0] mem_rddata
);

    // ---- the memory's timings, in clocks of the logic (4 memory clocks each) ----
    localparam T_XPR = 27;      // CKE high to the first mode register: tRFC + 10 ns, 108
    localparam T_MRD = 1;       // between mode registers: 4
    localparam T_MOD = 3;       // the last one to anything else: 12
    localparam T_ZQ = 128;      // ZQ calibration, and the DLL's lock: 512
    localparam T_RCD = 2;       // ACT to RD/WR: 13.75 ns, 6
    localparam T_RP = 2;        // PRE to ACT: 6
    localparam T_RAS = 4;       // ACT to PRE: 35 ns, 14
    localparam T_WR_PRE = 4;    // WR to PRE: CWL 5 + 4 + tWR 6 = 15
    localparam T_RD_PRE = 1;    // RD to PRE: tRTP 4
    localparam T_WR_RD = 4;     // WR to RD: CWL 5 + 4 + tWTR 4 = 13
    localparam T_RD_WR = 2;     // RD to WR: CL 6 + 4 + 2 - CWL 5 = 7
    localparam T_RFC = 26;      // REF to anything: 260 ns, 104
    localparam T_FAW = 5;       // four ACTs: 50 ns, 20

    // ---- mode registers (JEDEC DDR3): BL8, CL 6, WR 6, DLL reset; DLL on, 34 ohms, RTT_NOM;
    // CWL 5 ----
    localparam [14:0] MR0 = 15'h0520;
    localparam [14:0] MR1 = 15'h0002 | RTT_NOM;
    localparam [14:0] MR2 = 15'h0000;
    localparam [14:0] MR3 = 15'h0000;

    // ---- the FIFO's pointers, in words ----
    reg [WORD_BITS:0] wp = 0;           // the next word to write
    reg [WORD_BITS:0] issued = 0;       // the next word to read from the memory
    reg [WORD_BITS:0] taken = 0;        // the next word to hand on
    assign used = wp - taken;
    // words it can still take: counted down and up rather than worked out from the pointers,
    // so that "full" is a compare with 0 on the path that chooses the command
    reg [WORD_BITS:0] free = 1 << WORD_BITS;
    wire stored_full = free == 0;
    // words in the memory not yet asked for (wp != issued): kept in a register for the same
    // reason, set by a write and, for a read, worked out from the pointers off that path
    reg stored = 1'b0;

    // read data on its way and in the queue
    localparam QUEUE = 1 << QUEUE_BITS;
    reg [127:0] queue [0:QUEUE-1];
    reg [QUEUE_BITS:0] q_wp = 0;
    reg [QUEUE_BITS:0] q_rp = 0;
    wire [QUEUE_BITS:0] q_used = q_wp - q_rp;
    // places in the queue not yet promised to a read: one less for each read asked for, one
    // more for each word taken; counted for the same reason as free
    reg [QUEUE_BITS:0] q_free = QUEUE;
    wire room = q_free != 0;
    assign rd_valid = q_used != 0;
    assign rd_data = queue[q_rp[QUEUE_BITS-1:0]];

    always @(posedge clk) begin
        if (mem_rdvalid) queue[q_wp[QUEUE_BITS-1:0]] <= mem_rddata;
    end

    // ---- where a word lies ----
    function [2:0] bank_of(input [WORD_BITS:0] w);
        bank_of = w[9:7];
    endfunction
    function [14:0] row_of(input [WORD_BITS:0] w);
        row_of = w[WORD_BITS-1:10];
    endfunction
    function [14:0] col_of(input [WORD_BITS:0] w);
        col_of = {5'd0, w[6:0], 3'b000};
    endfunction

    // ---- the banks ----
    reg [7:0]  open = 8'd0;
    reg [14:0] open_row [0:7];
    reg [7:0]  act_wait [0:7];          // clocks until an ACT may go
    reg [7:0]  rw_wait  [0:7];          // until a RD or WR
    reg [7:0]  pre_wait [0:7];          // until a PRE
    reg [3:0]  wr_rd_wait = 0;
    reg [3:0]  rd_wr_wait = 0;
    reg [7:0]  faw [0:3];               // clocks since each of the last four ACTs
    integer i;
    initial begin
        for (i = 0; i < 8; i = i + 1) begin
            open_row[i] = 15'd0;
            act_wait[i] = 8'd0;
            rw_wait[i] = 8'd0;
            pre_wait[i] = 8'd0;
        end
        for (i = 0; i < 4; i = i + 1) faw[i] = 8'hFF;
    end

    // ---- start-up ----
    localparam S_RESET = 4'd0, S_CKE = 4'd1, S_MR2 = 4'd3, S_MR3 = 4'd4,
               S_MR1 = 4'd5, S_MR0 = 4'd6, S_ZQ = 4'd7, S_ZQ_WAIT = 4'd8, S_RUN = 4'd9;
    reg [3:0]  state = S_RESET;
    reg [16:0] wait_count = 0;

    // ---- refresh ----
    reg [11:0] refresh_count = 0;
    reg [3:0]  refreshes_owed = 0;

    // ---- writes and reads in runs ----
    reg        reading = 1'b0;
    reg [7:0]  run_left = RUN;

    // what is wanted now
    wire can_write = !stored_full && wr_valid;
    wire can_read = stored && room;
    wire switch = reading ? (!can_read || run_left == 0) && can_write
                          : (!can_write || run_left == 0) && can_read;
    wire go_read = reading ^ switch;
    wire want = go_read ? can_read : can_write;
    wire [WORD_BITS:0] word = go_read ? issued : wp;
    wire [2:0]  b = bank_of(word);
    wire [14:0] row = row_of(word);
    // The bank's state is looked at for both words, the next to read and the next to write,
    // and only then chosen by go_read: comparing the open row after the choice put the row
    // compare behind the choice of a run, on the way to wr_ready.
    wire [2:0] b_rd = bank_of(issued);
    wire [2:0] b_wr = bank_of(wp);
    wire hit_rd = open[b_rd] && open_row[b_rd] == row_of(issued);
    wire hit_wr = open[b_wr] && open_row[b_wr] == row_of(wp);
    wire hit = go_read ? hit_rd : hit_wr;
    wire is_open = go_read ? open[b_rd] : open[b_wr];
    wire rw_ok = go_read ? rw_wait[b_rd] == 0 : rw_wait[b_wr] == 0;
    wire pre_ok = go_read ? pre_wait[b_rd] == 0 : pre_wait[b_wr] == 0;
    wire act_ok = go_read ? act_wait[b_rd] == 0 : act_wait[b_wr] == 0;
    wire turn_ok = go_read ? wr_rd_wait == 0 : rd_wr_wait == 0;
    wire faw_ok = faw[3] >= T_FAW;
    wire refresh_due = refreshes_owed != 0;
    reg  all_pre_ok;
    reg  all_act_ok;
    always @(*) begin
        all_pre_ok = 1'b1;
        all_act_ok = 1'b1;
        for (i = 0; i < 8; i = i + 1) begin
            if (open[i] && pre_wait[i] != 0) all_pre_ok = 1'b0;
            if (act_wait[i] != 0) all_act_ok = 1'b0;
        end
    end

    // the command of this clock
    localparam C_NOP = 3'd0, C_WRITE = 3'd1, C_READ = 3'd2, C_ACT = 3'd3, C_PRE = 3'd4,
               C_PREA = 3'd5, C_REF = 3'd6;
    reg [2:0] cmd;
    always @(*) begin
        cmd = C_NOP;
        if (state == S_RUN) begin
            if (refresh_due) begin
                if (open != 0) cmd = all_pre_ok ? C_PREA : C_NOP;
                else if (all_act_ok) cmd = C_REF;
            end else if (want) begin
                if (hit) cmd = (rw_ok && turn_ok) ? (go_read ? C_READ : C_WRITE) : C_NOP;
                else if (is_open) cmd = pre_ok ? C_PRE : C_NOP;
                else cmd = (act_ok && faw_ok) ? C_ACT : C_NOP;
            end
        end
    end
    assign wr_ready = cmd == C_WRITE;

    task command(input cs_n, input ras_n, input cas_n, input we_n);
        begin
            mem_cs_n <= cs_n;
            mem_ras_n <= ras_n;
            mem_cas_n <= cas_n;
            mem_we_n <= we_n;
        end
    endtask

    always @(posedge clk) begin
        // a NOP unless something else is said below
        command(1'b0, 1'b1, 1'b1, 1'b1);
        for (i = 0; i < 8; i = i + 1) begin
            if (act_wait[i] != 0) act_wait[i] <= act_wait[i] - 1'b1;
            if (rw_wait[i] != 0) rw_wait[i] <= rw_wait[i] - 1'b1;
            if (pre_wait[i] != 0) pre_wait[i] <= pre_wait[i] - 1'b1;
        end
        if (wr_rd_wait != 0) wr_rd_wait <= wr_rd_wait - 1'b1;
        if (rd_wr_wait != 0) rd_wr_wait <= rd_wr_wait - 1'b1;
        for (i = 0; i < 4; i = i + 1) if (faw[i] != 8'hFF) faw[i] <= faw[i] + 1'b1;
        if (wait_count != 0) wait_count <= wait_count - 1'b1;

        if (rst) begin
            state <= S_RESET;
            ready <= 1'b0;
            mem_reset_n <= 1'b0;
            mem_cke <= 1'b0;
            wait_count <= RESET_CLOCKS - 1;
            open <= 8'd0;
            wp <= 0;
            issued <= 0;
            stored <= 1'b0;
            taken <= 0;
            q_wp <= 0;
            q_rp <= 0;
            free <= 1 << WORD_BITS;
            q_free <= QUEUE;
            refresh_count <= 0;
            refreshes_owed <= 0;
            reading <= 1'b0;
            run_left <= RUN;
        end else begin
            case (state)
                S_RESET: if (wait_count == 0) begin
                    mem_reset_n <= 1'b1;
                    wait_count <= CKE_CLOCKS - 1;
                    state <= S_CKE;
                end
                S_CKE: if (wait_count == 0) begin
                    mem_cke <= 1'b1;
                    wait_count <= T_XPR - 1;
                    state <= S_MR2;
                end
                S_MR2, S_MR3, S_MR1, S_MR0: if (wait_count == 0) begin
                    command(1'b0, 1'b0, 1'b0, 1'b0);
                    mem_ba <= state == S_MR2 ? 3'd2 : state == S_MR3 ? 3'd3 : state == S_MR1 ? 3'd1 : 3'd0;
                    mem_a <= state == S_MR2 ? MR2 : state == S_MR3 ? MR3 : state == S_MR1 ? MR1 : MR0;
                    wait_count <= state == S_MR0 ? T_MOD - 1 : T_MRD - 1;
                    state <= state + 1'b1;
                end
                S_ZQ: if (wait_count == 0) begin
                    command(1'b0, 1'b1, 1'b1, 1'b0);   // ZQCL
                    mem_a <= 15'h0400;
                    wait_count <= T_ZQ - 2;   // and a clock to S_RUN
                    state <= S_ZQ_WAIT;
                end
                S_ZQ_WAIT: if (wait_count == 0) begin
                    state <= S_RUN;
                    ready <= 1'b1;
                end
                default: begin
                    // refresh: one owed every REFRESH_CLOCKS, paid when the banks allow
                    if (refresh_count == REFRESH_CLOCKS - 1) refresh_count <= 0;
                    else refresh_count <= refresh_count + 1'b1;
                    if (refresh_count == REFRESH_CLOCKS - 1 && cmd != C_REF) refreshes_owed <= refreshes_owed + 1'b1;
                    else if (refresh_count != REFRESH_CLOCKS - 1 && cmd == C_REF) refreshes_owed <= refreshes_owed - 1'b1;

                    if (want && !refresh_due) begin
                        reading <= go_read;
                        if (switch) run_left <= RUN;
                    end
                    case (cmd)
                        C_WRITE, C_READ: begin
                            command(1'b0, 1'b1, 1'b0, cmd == C_READ);
                            mem_ba <= b;
                            mem_a <= col_of(word);
                            pre_wait[b] <= cmd == C_WRITE ? T_WR_PRE - 1 : (pre_wait[b] > T_RD_PRE ? pre_wait[b] - 1'b1 : T_RD_PRE - 1);
                            // a run that ended with nothing on the other side starts again
                            run_left <= (switch || run_left == 0 ? RUN : run_left) - 1'b1;
                            if (cmd == C_WRITE) begin
                                mem_wrdata <= wr_data;
                                wp <= wp + 1'b1;
                                stored <= 1'b1;
                                wr_rd_wait <= T_WR_RD - 1;
                            end else begin
                                issued <= issued + 1'b1;
                                stored <= issued + 1'b1 != wp;
                                rd_wr_wait <= T_RD_WR - 1;
                            end
                        end
                        C_ACT: begin
                            command(1'b0, 1'b0, 1'b1, 1'b1);
                            mem_ba <= b;
                            mem_a <= row;
                            open[b] <= 1'b1;
                            open_row[b] <= row;
                            rw_wait[b] <= T_RCD - 1;
                            pre_wait[b] <= T_RAS - 1;
                            faw[0] <= 8'd1;
                            for (i = 1; i < 4; i = i + 1)
                                faw[i] <= faw[i-1] == 8'hFF ? 8'hFF : faw[i-1] + 1'b1;
                        end
                        C_PRE: begin
                            command(1'b0, 1'b0, 1'b1, 1'b0);
                            mem_ba <= b;
                            mem_a <= 15'd0;
                            open[b] <= 1'b0;
                            act_wait[b] <= T_RP - 1;
                        end
                        C_PREA: begin
                            command(1'b0, 1'b0, 1'b1, 1'b0);
                            mem_a <= 15'h0400;
                            open <= 8'd0;
                            for (i = 0; i < 8; i = i + 1) act_wait[i] <= T_RP - 1;
                        end
                        C_REF: begin
                            command(1'b0, 1'b0, 1'b0, 1'b1);
                            for (i = 0; i < 8; i = i + 1) act_wait[i] <= T_RFC - 1;
                        end
                        default: ;
                    endcase
                end
            endcase

            // the read queue
            if (mem_rdvalid) q_wp <= q_wp + 1'b1;
            if (rd_valid && rd_ready) begin
                q_rp <= q_rp + 1'b1;
                taken <= taken + 1'b1;
            end
            free <= free - (cmd == C_WRITE && state == S_RUN) + (rd_valid && rd_ready);
            q_free <= q_free - (cmd == C_READ && state == S_RUN) + (rd_valid && rd_ready);
        end
    end

endmodule

`default_nettype wire
