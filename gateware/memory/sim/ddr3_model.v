// SPDX-License-Identifier: Apache-2.0
//
// The board's DDR3 (a Micron MT41K256M16, 16 bits wide, 8 banks) for the simulator, our own,
// written from the rules of DDR3 as JEDEC states them: not a model of the pins but of the
// commands, as the controller (rtl/ddr3_fifo.v) hands them to the PHY, one in each clock of the
// logic, which is four of the memory's. Each command is timed in the memory's clocks (the logic
// clock's count times four) and checked against the rules below; a broken one prints FAIL with
// the rule and stops. Write data comes with its command; read data goes back READ_LATENCY clocks
// of the logic after its command, as the PHY will hand it on.
//
// What is checked, at DDR3-800 (400 MHz, 2.5 ns a clock):
//   - start-up: RESET# low 200 us, then CKE low 500 us, then tXPR before the first mode
//     register; MR2, MR3, MR1, MR0 all set before ZQCL; tMRD between them and tMOD after;
//     tZQinit and tDLLK after ZQCL before an ACT or REF; nothing but NOP while CKE is low
//   - the modes the rest relies on: bursts of 8, CL 6, CWL 5, the DLL on, write recovery of at
//     least tWR
//   - per bank: ACT only on a closed bank, tRP after its PRE, tRC after its last ACT; RD and WR
//     only on an open bank, tRCD after its ACT; PRE tRAS after its ACT, tRTP after a RD and
//     CWL + 4 + tWR after a WR
//   - across banks: tRRD and tFAW between ACTs; tCCD between bursts; CWL + 4 + tWTR from a WR
//     to a RD; CL + 4 + 2 - CWL from a RD to a WR
//   - refresh: REF only with every bank closed and tRP after their PRE, tRFC after it; never
//     more than 8 refreshes owed (one is owed every tREFI, 7.8 us)
// The store holds 2^STORE_BITS bursts; a row beyond it is an error of the testbench.

`timescale 1ns / 1ps
`default_nettype none

module ddr3_model #(
    parameter STORE_BITS = 14,          // bursts kept: 2^STORE_BITS, at least 11
    parameter READ_LATENCY = 4,         // logic clocks from a RD to its data
    parameter RESET_MIN = 80000,        // memory clocks: 200 us
    parameter CKE_MIN = 200000          // 500 us
) (
    input  wire         clk,
    input  wire         reset_n,
    input  wire         cke,
    input  wire         cs_n,
    input  wire         ras_n,
    input  wire         cas_n,
    input  wire         we_n,
    input  wire [2:0]   ba,
    input  wire [14:0]  a,
    input  wire [127:0] wrdata,
    output reg          rdvalid = 1'b0,
    output reg  [127:0] rddata = 128'd0
);

    // the rules, in memory clocks of 2.5 ns
    localparam CL = 6, CWL = 5, BURST = 4;
    localparam T_XPR = 108, T_MRD = 4, T_MOD = 12, T_ZQINIT = 512, T_DLLK = 512;
    localparam T_RCD = 6, T_RP = 6, T_RAS = 14, T_RC = 20, T_RRD = 4, T_FAW = 20, T_CCD = 4;
    localparam T_WR = 6, T_WTR = 4, T_RTP = 4, T_RFC = 104, T_REFI = 3120;

    localparam NEVER = -64'sd1000000000;

    reg signed [63:0] now = 0;          // memory clocks since the start
    always @(posedge clk) now <= now + 4;

    // the store
    reg [127:0] store [0:(1 << STORE_BITS) - 1];

    // start-up
    reg signed [63:0] reset_low_since = 0, reset_high_at = NEVER, cke_high_at = NEVER;
    reg signed [63:0] last_mrs = NEVER, zq_at = NEVER, dll_reset_at = NEVER;
    reg [3:0] mrs_set = 4'd0;
    reg started = 1'b0;                 // ZQCL given
    reg [14:0] mr [0:3];

    // banks
    reg [7:0] open = 8'd0;
    reg [14:0] row [0:7];
    reg signed [63:0] act_at [0:7], pre_at [0:7], rd_at_bank [0:7], wr_at_bank [0:7];
    reg signed [63:0] acts [0:3];       // the last four ACTs
    reg signed [63:0] last_rd = NEVER, last_wr = NEVER, last_ref = NEVER, run_from = NEVER;
    integer refreshes = 0;
    integer i;
    initial begin
        for (i = 0; i < 8; i = i + 1) begin
            row[i] = 0;
            act_at[i] = NEVER;
            pre_at[i] = NEVER;
            rd_at_bank[i] = NEVER;
            wr_at_bank[i] = NEVER;
        end
        for (i = 0; i < 4; i = i + 1) begin
            acts[i] = NEVER;
            mr[i] = 15'd0;
        end
    end

    // reads on their way back
    reg [READ_LATENCY-1:0] pipe_valid = 0;
    reg [127:0] pipe_data [0:READ_LATENCY-1];

    task fail(input [8*72-1:0] what);
        begin
            $display("FAIL: the memory at clock %0d: %0s", now, what);
            $finish;
        end
    endtask

    task need(input ok, input [8*72-1:0] what);
        if (!ok) fail(what);
    endtask

    wire nop = cs_n || (ras_n && cas_n && we_n);
    wire is_mrs = !cs_n && !ras_n && !cas_n && !we_n;
    wire is_ref = !cs_n && !ras_n && !cas_n && we_n;
    wire is_pre = !cs_n && !ras_n && cas_n && !we_n;
    wire is_act = !cs_n && !ras_n && cas_n && we_n;
    wire is_wr = !cs_n && ras_n && !cas_n && !we_n;
    wire is_rd = !cs_n && ras_n && !cas_n && we_n;
    wire is_zq = !cs_n && ras_n && cas_n && !we_n;

    // where a burst is kept
    function [STORE_BITS-1:0] slot(input [14:0] r, input [2:0] bk, input [14:0] col);
        slot = {r[STORE_BITS-11:0], bk, col[9:3]};
    endfunction

    // the modes the rules rely on, read back from the registers set
    wire [3:0] cl_set = {mr[0][6:4], mr[0][2]};  // A6 A5 A4 A2: 0100 is CL 6
    wire [2:0] wr_set = mr[0][11:9];        // 1: 5, 2: 6, 3: 7, 4: 8, 5: 10, 6: 12

    always @(posedge clk) begin
        // the read pipe
        pipe_valid <= {pipe_valid[READ_LATENCY-2:0], 1'b0};
        for (i = READ_LATENCY - 1; i > 0; i = i - 1) pipe_data[i] <= pipe_data[i-1];
        rdvalid <= pipe_valid[READ_LATENCY-2];
        rddata <= pipe_data[READ_LATENCY-2];

        if (!reset_n) begin
            if (reset_high_at != NEVER) fail("RESET# went low again");
            need(!cke, "CKE high while RESET# is low");
        end else begin
            if (reset_high_at == NEVER) begin
                reset_high_at = now;
                need(now - reset_low_since >= RESET_MIN, "RESET# high before 200 us");
            end
            if (cke && cke_high_at == NEVER) begin
                cke_high_at = now;
                need(now - reset_high_at >= CKE_MIN, "CKE high before 500 us after RESET#");
            end
            if (!cke) begin
                need(cke_high_at == NEVER, "CKE low after it went high");
                need(nop, "a command while CKE is low");
            end else if (!nop) begin
                need(now - cke_high_at >= T_XPR, "a command before tXPR after CKE");
                if (is_mrs) begin
                    need(!started, "a mode register after ZQCL");
                    need(now - last_mrs >= T_MRD, "a mode register within tMRD of the last");
                    need(open == 0, "a mode register with a bank open");
                    mr[ba[1:0]] = a;
                    mrs_set[ba[1:0]] = 1'b1;
                    need(ba[2] == 1'b0, "a mode register of a bank above 3");
                    if (ba[1:0] == 2'd0 && a[8]) dll_reset_at = now;
                    last_mrs = now;
                end else begin
                    need(now - last_mrs >= T_MOD, "a command within tMOD of a mode register");
                    if (is_zq) begin
                        need(mrs_set == 4'hF, "ZQCL before all four mode registers");
                        need(a[10], "ZQCS where the start needs ZQCL");
                        need(mr[0][1:0] == 2'b00, "MR0: not bursts of 8");
                        need(cl_set == 4'b0100, "MR0: not CL 6");
                        need(wr_set >= 3'd2, "MR0: write recovery below tWR");
                        need(mr[1][0] == 1'b0, "MR1: the DLL off");
                        need(mr[1][7] == 1'b0, "MR1: write levelling left on");
                        need(mr[2][5:3] == 3'd0, "MR2: not CWL 5");
                        need(dll_reset_at != NEVER, "no DLL reset");
                        zq_at = now;
                        started = 1'b1;
                        run_from = now;
                    end else begin
                        need(started, "a command before ZQCL");
                        need(now - zq_at >= T_ZQINIT, "a command within tZQinit of ZQCL");
                        need(now - dll_reset_at >= T_DLLK, "a command within tDLLK of the DLL reset");
                        if (is_act) begin
                            need(!open[ba], "ACT on an open bank");
                            need(now - pre_at[ba] >= T_RP, "ACT within tRP of its bank's PRE");
                            need(now - act_at[ba] >= T_RC, "ACT within tRC of its bank's ACT");
                            need(now - acts[0] >= T_RRD, "ACT within tRRD of the last ACT");
                            need(now - acts[3] >= T_FAW, "a fifth ACT within tFAW");
                            need(now - last_ref >= T_RFC, "ACT within tRFC of a REF");
                            need(a < (1 << (STORE_BITS - 10)), "a row beyond the model's store");
                            open[ba] = 1'b1;
                            row[ba] = a;
                            act_at[ba] = now;
                            acts[3] = acts[2];
                            acts[2] = acts[1];
                            acts[1] = acts[0];
                            acts[0] = now;
                        end else if (is_pre) begin
                            for (i = 0; i < 8; i = i + 1) begin
                                if ((a[10] || ba == i) && open[i]) begin
                                    need(now - act_at[i] >= T_RAS, "PRE within tRAS of its ACT");
                                    need(now - rd_at_bank[i] >= T_RTP, "PRE within tRTP of a RD");
                                    need(now - wr_at_bank[i] >= CWL + BURST + T_WR, "PRE within tWR of a WR");
                                    open[i] = 1'b0;
                                    pre_at[i] = now;
                                end
                            end
                        end else if (is_ref) begin
                            need(open == 0, "REF with a bank open");
                            for (i = 0; i < 8; i = i + 1)
                                need(now - pre_at[i] >= T_RP, "REF within tRP of a PRE");
                            need(now - last_ref >= T_RFC, "REF within tRFC of the last");
                            last_ref = now;
                            refreshes = refreshes + 1;
                        end else if (is_wr || is_rd) begin
                            need(open[ba], "RD or WR on a closed bank");
                            need(now - act_at[ba] >= T_RCD, "RD or WR within tRCD of its ACT");
                            need(now - last_rd >= T_CCD && now - last_wr >= T_CCD, "bursts closer than tCCD");
                            need(a[2:0] == 3'd0, "a burst not at a column of 8");
                            need(!a[10], "an auto-precharge the controller does not use");
                            if (is_wr) begin
                                need(now - last_rd >= CL + BURST + 2 - CWL, "WR too soon after a RD");
                                store[slot(row[ba], ba, a)] = wrdata;
                                last_wr = now;
                                wr_at_bank[ba] = now;
                            end else begin
                                need(now - last_wr >= CWL + BURST + T_WTR, "RD within tWTR of a WR");
                                pipe_valid[0] <= 1'b1;
                                pipe_data[0] <= store[slot(row[ba], ba, a)];
                                last_rd = now;
                                rd_at_bank[ba] = now;
                            end
                        end else begin
                            fail("a command the controller does not use");
                        end
                    end
                end
            end
            // refreshes owed: one every tREFI since the start, at most 8 behind
            if (started && (now - run_from) / T_REFI - refreshes > 8)
                fail("more than 8 refreshes owed");
        end
    end

endmodule

`default_nettype wire
