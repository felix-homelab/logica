// SPDX-License-Identifier: Apache-2.0
//
// Stand-ins of our own for the suite's clock and I/O primitives, for sim/memory_start_tb.v
// only: written from the facts in PROVENANCE.md (what each does at its start), not from the
// suite's models, and only as far as the start of the clocks needs them. Never built.
//
// - the PLL: CLKOUT0 at 400 MHz, LOCK high LOCK_NS after the start (a testbench may move it);
// - the I/O clock buffer: with GATE_EN, DI taken on two falling edges of CLKIN in turn, and
//   CLKOUT the clock while the second is high;
// - the divider by 4: held while RST_N is low; the first rising edge after it lets go arms it,
//   and from the next on it counts, its output a clock of four;
// - the serialiser in OSER8: held while RST is high; the first rising edge of SERCLK after it
//   lets go arms it, and from the next on it counts the edges 0 to 3 and takes the word that
//   RCLK last registered at count 2; its bits leave two to an edge of SERCLK, DI[0] first.

`timescale 1ns / 1ps
`default_nettype none

module GTP_GRS (input wire GRS_N);
    wire GRSNET = GRS_N;
endmodule

module GTP_PLL_E1 #(
    parameter CLKIN_FREQ = 50.0, parameter STATIC_RATIOI = 1, parameter STATIC_RATIOF = 16,
    parameter STATIC_RATIO0 = 2, parameter STATIC_DUTY0 = 2, parameter INTERNAL_FB = "ENABLE",
    parameter EXTERNAL_FB = "DISABLE", parameter BANDWIDTH = "OPTIMIZED",
    parameter SIM_DEVICE = "PGL22G"
) (
    output reg  CLKOUT0 = 1'b0,
    output wire CLKOUT0_EXT, CLKOUT1, CLKOUT2, CLKOUT3, CLKOUT4, CLKOUT5, CLKSWITCH_FLAG,
    output reg  LOCK = 1'b0,
    input  wire CLKIN1, CLKIN2, CLKFB, CLKIN_SEL, CLKIN_SEL_EN, PFDEN,
    input  wire [9:0] RATIOI, RATIO0, RATIO1, RATIO2, RATIO3, RATIO4, RATIOF,
    input  wire [9:0] DUTY0, DUTY1, DUTY2, DUTY3, DUTY4, DUTYF,
    input  wire [2:0] PHASE0, PHASE1, PHASE2, PHASE3, PHASE4, PHASEF,
    input  wire [9:0] CPHASE0, CPHASE1, CPHASE2, CPHASE3, CPHASE4, CPHASEF,
    input  wire CLKOUT0_SYN, CLKOUT0_EXT_SYN, CLKOUT1_SYN, CLKOUT2_SYN, CLKOUT3_SYN,
    input  wire CLKOUT4_SYN, CLKOUT5_SYN, PLL_PWD, RST, RSTODIV_PHASE
);
    real LOCK_NS = 5000.0;
    assign {CLKOUT0_EXT, CLKOUT1, CLKOUT2, CLKOUT3, CLKOUT4, CLKOUT5, CLKSWITCH_FLAG} = 7'd0;
    // locked to the input from the start: a rising edge of CLKOUT0 with every one of a
    // 50 MHz CLKIN1 that rises at 10 ns, as the testbench's does
    initial begin
        #10;
        forever begin
            CLKOUT0 = 1'b1; #1.25;
            CLKOUT0 = 1'b0; #1.25;
        end
    end
    initial begin
        #(LOCK_NS);
        LOCK = 1'b1;
    end
endmodule

module GTP_IOCLKBUF #(parameter GATE_EN = "FALSE") (
    output wire CLKOUT,
    input  wire CLKIN,
    input  wire DI
);
    reg first = 1'b0, second = 1'b0;
    always @(negedge CLKIN) begin
        first <= DI;
        second <= first;
    end
    assign CLKOUT = GATE_EN == "TRUE" ? CLKIN & second : CLKIN;
endmodule

module GTP_IOCLKDIV #(parameter DIV_FACTOR = "4", parameter GRS_EN = "TRUE") (
    output reg  CLKDIVOUT = 1'b0,
    input  wire CLKIN,
    input  wire RST_N
);
    reg       armed = 1'b0;
    reg [1:0] count = 2'd0;
    always @(posedge CLKIN or negedge RST_N)
        if (!RST_N) begin
            armed <= 1'b0;
            count <= 2'd0;
            CLKDIVOUT <= 1'b0;
        end else begin
            armed <= 1'b1;
            if (armed) begin
                count <= count + 2'd1;
                if (count == 2'd0) CLKDIVOUT <= 1'b1;
                if (count == 2'd2) CLKDIVOUT <= 1'b0;
            end
        end
endmodule

module GTP_CLKBUFG (output wire CLKOUT, input wire CLKIN);
    assign CLKOUT = CLKIN;
endmodule

module GTP_OSERDES #(
    parameter OSERDES_MODE = "OSER8", parameter WL_EXTEND = "FALSE", parameter GRS_EN = "TRUE",
    parameter LRS_EN = "TRUE", parameter TSDDR_INIT = 1'b0
) (
    output wire       DO,
    output wire       TQ,
    input  wire [7:0] DI,
    input  wire [3:0] TI,
    input  wire       RCLK,
    input  wire       SERCLK,
    input  wire       OCLK,
    input  wire       RST
);
    reg [7:0] taken = 8'd0;             // DI at RCLK
    always @(posedge RCLK or posedge RST)
        if (RST) taken <= 8'd0;
        else taken <= DI;
    reg       armed = 1'b0;
    reg [1:0] count = 2'd0;
    reg [7:0] shift = 8'd0;
    always @(posedge SERCLK or posedge RST)
        if (RST) begin
            armed <= 1'b0;
            count <= 2'd0;
            shift <= 8'd0;
        end else begin
            armed <= 1'b1;
            if (armed) count <= count + 2'd1;
            shift <= armed && count == 2'd2 ? taken : shift >> 2;
        end
    // two bits to a period of SERCLK: the first while it is high
    assign DO = SERCLK ? shift[0] : shift[1];
    assign TQ = 1'b0;
endmodule

`default_nettype wire
