// SPDX-License-Identifier: Apache-2.0
//
// The clock the capture designs sample on. With PLL = 1 the PGL22G's PLL makes 100 MHz from
// the board's 50 MHz oscillator: the oscillator's period times RATIOI over RATIOF is the VCO's
// (600 MHz here), and an output's is the VCO's times its own ratio. Its duty is counted in
// half periods of the VCO, so a duty equal to the ratio is half and half. `ready` is the
// PLL's lock: until then the clock is not to be trusted, and the core holds its sampling side
// in reset.
//
// With PLL = 0 the clock is the oscillator itself and `ready` is high: that is what the
// simulations use, which have no model of the PLL, and what the designs did before.
//
// The PLL's names (GTP_PLL_E1, its parameters and ports) are from the simulation model that
// comes with Pango Design Suite (PROVENANCE.md); nothing of the model is used in this file.

`default_nettype none

module sample_clock #(
    parameter PLL = 1
) (
    input  wire clk_50m,
    output wire clk,
    output wire ready
);

    generate
        if (PLL != 0) begin : made
            wire made_clk;

            GTP_PLL_E1 #(
                .CLKIN_FREQ(50.0),
                .STATIC_RATIOI(1),
                .STATIC_RATIOF(12),     // 50 MHz x 12 = 600 MHz
                .STATIC_RATIO0(6),      // 600 MHz / 6 = 100 MHz
                .STATIC_DUTY0(6),
                .INTERNAL_FB("ENABLE"),
                .EXTERNAL_FB("DISABLE"),
                .BANDWIDTH("OPTIMIZED"),
                .SIM_DEVICE("PGL22G")
            ) pll (
                .CLKOUT0(made_clk),
                .CLKOUT0_EXT(),
                .CLKOUT1(),
                .CLKOUT2(),
                .CLKOUT3(),
                .CLKOUT4(),
                .CLKOUT5(),
                .CLKSWITCH_FLAG(),
                .LOCK(ready),
                .CLKIN1(clk_50m),
                .CLKIN2(1'b0),
                .CLKFB(1'b0),
                .CLKIN_SEL(1'b0),
                .CLKIN_SEL_EN(1'b0),
                .PFDEN(1'b0),
                .RATIOI(10'd0),
                .RATIO0(10'd0),
                .RATIO1(10'd0),
                .RATIO2(10'd0),
                .RATIO3(10'd0),
                .RATIO4(10'd0),
                .RATIOF(10'd0),
                .DUTY0(10'd0),
                .DUTY1(10'd0),
                .DUTY2(10'd0),
                .DUTY3(10'd0),
                .DUTY4(10'd0),
                .DUTYF(10'd0),
                .PHASE0(3'd0),
                .PHASE1(3'd0),
                .PHASE2(3'd0),
                .PHASE3(3'd0),
                .PHASE4(3'd0),
                .PHASEF(3'd0),
                .CPHASE0(10'd0),
                .CPHASE1(10'd0),
                .CPHASE2(10'd0),
                .CPHASE3(10'd0),
                .CPHASE4(10'd0),
                .CPHASEF(10'd0),
                .CLKOUT0_SYN(1'b0),
                .CLKOUT0_EXT_SYN(1'b0),
                .CLKOUT1_SYN(1'b0),
                .CLKOUT2_SYN(1'b0),
                .CLKOUT3_SYN(1'b0),
                .CLKOUT4_SYN(1'b0),
                .CLKOUT5_SYN(1'b0),
                .PLL_PWD(1'b0),
                .RST(1'b0),
                .RSTODIV_PHASE(1'b0)
            );

            GTP_CLKBUFG buffer (
                .CLKIN(made_clk),
                .CLKOUT(clk)
            );
        end else begin : plain
            assign clk = clk_50m;
            assign ready = 1'b1;
        end
    endgenerate

endmodule

`default_nettype wire
