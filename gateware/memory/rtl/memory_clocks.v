// SPDX-License-Identifier: Apache-2.0
//
// The clocks of the memory's interface (README.md, "The PHY"): from the 50 MHz oscillator the
// PLL makes 800 MHz, and from that the memory clock (400 MHz), and from that the logic's clock
// (100 MHz), with their edges together. Only CLKOUT0 reaches the I/O clock buffers, and a buffer drives
// the I/O of its own clock region only: the memory's pins are in two, (X0,Y0) and (X0,Y1), so
// the memory clock goes through two buffers (PROVENANCE.md, builds 87 and 88).
//
// The logic's clock is the memory clock divided by 4 in the I/O of (X0,Y0), not the PLL's
// CLKOUT2: the serialisers and deserialisers hand their words between the two clocks, and a
// logic clock from the PLL came to the I/O cells with a delay that each build placed
// differently, which slipped some cells' words by an I/O clock and left others on the edge
// (README.md, "The long test"). The divider starts when the PLL has locked.

`default_nettype none

module memory_clocks (
    input  wire clk_50m,
    output wire clk,            // 100 MHz, the logic
    output wire clk_io,         // 400 MHz, the I/O of region (X0,Y0)
    output wire clk_io_a,       // the same for region (X0,Y1)
    output wire ready
);

    wire made_io, locked;

    GTP_PLL_E1 #(
        .CLKIN_FREQ(50.0),
        .STATIC_RATIOI(1),
        .STATIC_RATIOF(16),     // 50 MHz x 16 = 800 MHz
        .STATIC_RATIO0(2),      // 800 MHz / 2 = 400 MHz: the memory clock
        .STATIC_DUTY0(2),
        .INTERNAL_FB("ENABLE"),
        .EXTERNAL_FB("DISABLE"),
        .BANDWIDTH("OPTIMIZED"),
        .SIM_DEVICE("PGL22G")
    ) pll (
        .CLKOUT0(made_io),
        .CLKOUT0_EXT(),
        .CLKOUT1(),
        .CLKOUT2(),
        .CLKOUT3(),
        .CLKOUT4(),
        .CLKOUT5(),
        .CLKSWITCH_FLAG(),
        .LOCK(locked),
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

    GTP_IOCLKBUF #(.GATE_EN("FALSE")) io_buffer (.CLKIN(made_io), .DI(1'b1), .CLKOUT(clk_io));
    wire divided;
    GTP_IOCLKDIV #(.DIV_FACTOR("4"), .GRS_EN("TRUE")) divider (
        .CLKIN(clk_io), .RST_N(locked), .CLKDIVOUT(divided));
    GTP_CLKBUFG logic_buffer (.CLKIN(divided), .CLKOUT(clk));
    GTP_IOCLKBUF #(.GATE_EN("FALSE")) io_a_buffer (.CLKIN(made_io), .DI(1'b1), .CLKOUT(clk_io_a));

    assign ready = locked;

endmodule

`default_nettype wire
