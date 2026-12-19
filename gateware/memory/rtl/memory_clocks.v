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
// (README.md, "The long test").
//
// Every serialiser and deserialiser, and the divider, counts the I/O clock's edges from the
// moment its reset lets go, and hands its word over at a fixed count (PROVENANCE.md, build
// 94 of the new server). A reset that lets go while the I/O clock runs reaches the cells over
// the fabric at different times, so when it lands near an edge some cells start an I/O clock
// after the others: their words slip by two slots, or the divider's clock meets them on the
// edge. That was the load in five that started wrong (README.md, "Loads that go wrong").
// With GATED the I/O clocks are stopped at their buffers first, the divider and the cells are
// let go while no edge comes, and then the buffers let the clock through: every cell of a
// region and the divider take the same first edge. This runs on the oscillator, which goes on
// while the I/O clock and the logic's clock are stopped. GATED = 0 is the start as it was,
// for the simulation that shows the difference (sim/memory_start_tb.v).

`default_nettype none

module memory_clocks #(
    parameter GATED = 1
) (
    input  wire clk_50m,
    output wire clk,            // 100 MHz, the logic
    output wire clk_io,         // 400 MHz, the I/O of region (X0,Y0)
    output wire clk_io_a,       // the same for region (X0,Y1)
    output wire io_rst,         // the reset of the PHY's serialisers and deserialisers
    output wire ready           // the clocks run, on `clk`: the logic may begin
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

    // ---- the start, on the oscillator: lock, then the resets let go with the clock held,
    // then the clock let through, then the logic told ----
    localparam LET_GO = 7'd64;      // 1.28 us of lock before the resets let go
    localparam OPEN = 7'd80;        // the gates open 320 ns after that
    localparam TELL = 7'd96;        // and the logic is told 320 ns later
    reg [1:0] lock_seen = 2'b00;
    reg [6:0] since = 7'd0;
    reg       cells_held = 1'b1;
    reg       gate = 1'b0;
    reg       running = 1'b0;
    always @(posedge clk_50m) begin
        lock_seen <= {lock_seen[0], locked};
        if (!lock_seen[1]) begin
            since <= 7'd0;
            cells_held <= 1'b1;
            gate <= 1'b0;
            running <= 1'b0;
        end else begin
            if (since != TELL) since <= since + 7'd1;
            if (since == LET_GO) cells_held <= 1'b0;
            if (since == OPEN) gate <= 1'b1;
            if (since == TELL) running <= 1'b1;
        end
    end

    // without GATED: the buffers always open, the cells and the divider let go with the lock
    wire pass = GATED ? gate : 1'b1;
    wire hold = GATED ? cells_held : !locked;
    GTP_IOCLKBUF #(.GATE_EN(GATED ? "TRUE" : "FALSE")) io_buffer (
        .CLKIN(made_io), .DI(pass), .CLKOUT(clk_io));
    wire divided;
    GTP_IOCLKDIV #(.DIV_FACTOR("4"), .GRS_EN("TRUE")) divider (
        .CLKIN(clk_io), .RST_N(!hold), .CLKDIVOUT(divided));
    GTP_CLKBUFG logic_buffer (.CLKIN(divided), .CLKOUT(clk));
    GTP_IOCLKBUF #(.GATE_EN(GATED ? "TRUE" : "FALSE")) io_a_buffer (
        .CLKIN(made_io), .DI(pass), .CLKOUT(clk_io_a));

    assign io_rst = hold;

    // `running` crosses to the logic's clock, which only runs once the gates are open
    reg [1:0] running_seen = 2'b00;
    always @(posedge clk) running_seen <= {running_seen[0], running};
    assign ready = GATED ? running_seen[1] : locked;

endmodule

`default_nettype wire
