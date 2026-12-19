// SPDX-License-Identifier: Apache-2.0
//
// The input clocks of the fast design (README.md, "Clocks"). From the board's 50 MHz
// oscillator a PLL makes a VCO of 1,000 MHz, and from it:
//
// - CLKOUT0, 500 MHz: the inputs' I/O clock. The deserialisers take the pins on both of its
//   edges, so a sample time is 1 ns (1 GS/s). Only CLKOUT0 reaches the I/O clock buffers, and
//   a buffer drives the I/O of its own clock region only (gateware/memory/PROVENANCE.md,
//   builds 87 and 88): the inputs are in the banks R1 and R2, so the clock goes through two
//   buffers, `clk_io_r1` and `clk_io_r2`, as in the timing probes 102 to 104 (issue #208).
// - the word clock, 125 MHz: the I/O clock divided by 4 in the I/O (`GTP_IOCLKDIV`), not a
//   PLL output, so that the deserialisers hand their words to a clock whose edges sit with
//   theirs wherever a build places the cells (gateware/memory/README.md, "The long test").
//
// The stream core runs on 100 MHz from a PLL of its own (gateware/stream/rtl/sample_clock.v),
// as in every capture design; the words cross to it through a FIFO (rtl/word_fifo.v).
//
// The deserialisers and the divider count the I/O clock's edges from the moment their reset
// lets go; a reset that reaches them at different times would start some an I/O clock after
// the others. So the start is the memory's (gateware/memory/rtl/memory_clocks.v): on the
// oscillator, after the lock the I/O clocks are held at their buffers, the cells and the
// divider let go while no edge comes, and then the buffers let the clock through, so every
// cell of a region and the divider take the same first edge. `io_rst` is on the oscillator's
// clock, which is in a group of its own (constraints/fast.fdc): it is not timed against the
// 500 MHz clock, which is what failed in the probes, where the reset came from a register on
// the word clock.
//
// The PLL's names and parameters are those of the memory's and the stream's designs
// (gateware/memory/PROVENANCE.md, gateware/stream/PROVENANCE.md); sim/fast_models.v has
// stand-ins of our own for the simulator.

`default_nettype none

module fast_clocks (
    input  wire clk_50m,
    output wire clk_io_r1,      // 500 MHz, the I/O of the inputs in bank R1
    output wire clk_io_r2,      // the same for bank R2
    output wire clk_word,       // 125 MHz, the deserialisers' words
    output wire io_rst,         // the deserialisers' reset, on clk_50m
    output wire word_ready      // on clk_word: the I/O clocks run, the words may be used
);

    wire made_io, locked;

    GTP_PLL_E1 #(
        .CLKIN_FREQ(50.0),
        .STATIC_RATIOI(1),
        .STATIC_RATIOF(20),     // 50 MHz x 20 = 1,000 MHz
        .STATIC_RATIO0(2),      // 1,000 MHz / 2 = 500 MHz: the I/O clock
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

    // ---- the start of the I/O, on the oscillator: lock, then the resets let go with the
    // clock held, then the clock let through, then the word side told ----
    localparam LET_GO = 7'd64;      // 1.28 us of lock before the resets let go
    localparam OPEN = 7'd80;        // the gates open 320 ns after that
    localparam TELL = 7'd96;        // and the words are used 320 ns later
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

    GTP_IOCLKBUF #(.GATE_EN("TRUE")) r1_buffer (.CLKIN(made_io), .DI(gate), .CLKOUT(clk_io_r1));
    GTP_IOCLKBUF #(.GATE_EN("TRUE")) r2_buffer (.CLKIN(made_io), .DI(gate), .CLKOUT(clk_io_r2));
    wire divided;
    GTP_IOCLKDIV #(.DIV_FACTOR("4"), .GRS_EN("TRUE")) divider (
        .CLKIN(clk_io_r1), .RST_N(!cells_held), .CLKDIVOUT(divided));
    GTP_CLKBUFG word_buffer (.CLKIN(divided), .CLKOUT(clk_word));

    assign io_rst = cells_held;

    // `running` crosses to the word clock, which only runs once the gates are open
    reg [1:0] running_seen = 2'b00;
    always @(posedge clk_word) running_seen <= {running_seen[0], running};
    assign word_ready = running_seen[1];

endmodule

`default_nettype wire
