// SPDX-License-Identifier: Apache-2.0
//
// Stand-ins of our own for the suite's clock and I/O primitives that the fast design uses, for
// sim/fast_tb.v only: written from the facts in gateware/memory/PROVENANCE.md and
// gateware/stream/PROVENANCE.md (what each does), not from the suite's models, and only as far
// as the design needs them. Never built.
//
// - the PLL: CLKOUT0 at the oscillator's 50 MHz times STATIC_RATIOF over STATIC_RATIOI and
//   STATIC_RATIO0, its first rising edge with the oscillator's at 10 ns; LOCK after 2 us;
// - the global clock buffer: the clock as it is;
// - the I/O clock buffer with GATE_EN: the clock while DI, taken on its falling edges, is high;
// - the divider by 4: held while RST_N is low; from the first rising edge after, a clock of
//   four of its input's;
// - the I/O delay: no delay (the design holds it at its setting);
// - the deserialiser in IDES8: the input taken on both edges of DESCLK, counted from the first
//   rising edge after RST lets go; at every fourth rising edge the 8 bits taken before it,
//   the first at bit 0, are handed over, and RCLK takes them at its next rising edge.

`timescale 1ns / 1ps
`default_nettype none

module GTP_PLL_E1 #(
    parameter CLKIN_FREQ = 50.0, parameter STATIC_RATIOI = 1, parameter STATIC_RATIOF = 12,
    parameter STATIC_RATIO0 = 6, parameter STATIC_DUTY0 = 6, parameter INTERNAL_FB = "ENABLE",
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
    localparam real HALF = 10.0 * STATIC_RATIOI * STATIC_RATIO0 / STATIC_RATIOF;
    assign {CLKOUT0_EXT, CLKOUT1, CLKOUT2, CLKOUT3, CLKOUT4, CLKOUT5, CLKSWITCH_FLAG} = 7'd0;
    initial begin
        #10;
        forever begin
            CLKOUT0 = 1'b1; #(HALF);
            CLKOUT0 = 1'b0; #(HALF);
        end
    end
    initial begin
        #2000;
        LOCK = 1'b1;
    end
endmodule

module GTP_CLKBUFG (input wire CLKIN, output wire CLKOUT);
    assign CLKOUT = CLKIN;
endmodule

module GTP_IOCLKBUF #(parameter GATE_EN = "FALSE") (
    output wire CLKOUT,
    input  wire CLKIN,
    input  wire DI
);
    reg open = 1'b0;
    always @(negedge CLKIN) open <= GATE_EN == "TRUE" ? DI : 1'b1;
    assign CLKOUT = CLKIN && open;
endmodule

module GTP_IOCLKDIV #(parameter DIV_FACTOR = "4", parameter GRS_EN = "TRUE") (
    input  wire CLKIN,
    input  wire RST_N,
    output reg  CLKDIVOUT = 1'b0
);
    reg [1:0] count = 2'd0;
    reg       armed = 1'b0;
    always @(posedge CLKIN or negedge RST_N) begin
        if (!RST_N) begin
            count <= 2'd0;
            armed <= 1'b0;
            CLKDIVOUT <= 1'b0;
        end else if (!armed) begin
            armed <= 1'b1;
        end else begin
            count <= count + 2'd1;
            if (count[0]) CLKDIVOUT <= !CLKDIVOUT;
        end
    end
endmodule

module GTP_IODELAY #(parameter DELAY_STEP = 0, parameter DELAY_DEPTH = 7) (
    output wire DO,
    output wire DELAY_OB,
    input  wire DI,
    input  wire LOAD_N,
    input  wire MOVE,
    input  wire DIRECTION
);
    assign DO = DI;
    assign DELAY_OB = 1'b0;
endmodule

module GTP_ISERDES #(
    parameter ISERDES_MODE = "IDES8", parameter GRS_EN = "TRUE", parameter LRS_EN = "TRUE"
) (
    input  wire       DI,
    input  wire       ICLK,
    input  wire       DESCLK,
    input  wire       RCLK,
    input  wire [2:0] WADDR,
    input  wire [2:0] RADDR,
    input  wire       RST,
    output reg  [7:0] DO = 8'd0
);
    reg [7:0] taken = 8'd0;     // the last 8 bits, the latest at the top
    reg [7:0] handed = 8'd0;
    reg [1:0] count = 2'd0;
    reg       armed = 1'b0;
    always @(posedge DESCLK or posedge RST) begin
        if (RST) begin
            count <= 2'd0;
            armed <= 1'b0;
        end else begin
            taken <= {DI, taken[7:1]};
            if (!armed) armed <= 1'b1;
            else begin
                count <= count + 2'd1;
                if (count == 2'd3) handed <= taken;
            end
        end
    end
    always @(negedge DESCLK) if (!RST) taken <= {DI, taken[7:1]};
    always @(posedge RCLK) DO <= handed;
endmodule

`default_nettype wire
