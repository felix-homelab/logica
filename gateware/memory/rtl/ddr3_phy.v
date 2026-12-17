// SPDX-License-Identifier: Apache-2.0
//
// The pins of the board's DDR3 (gateware/memory/README.md, "The PHY"): it takes the
// controller's command of each clock of the logic (rtl/ddr3_fifo.v) and its write data, puts
// them on the pins through serialisers, and hands back the read data from deserialisers.
//
// A clock of the logic is 8 bit slots on a pin, four of the memory's clocks; slot 0 is the
// first (DI[0] of a serialiser, DO[0] of a deserialiser). Every pin runs on the one memory
// clock, through the I/O clock buffer of its region (clk_io for (X0,Y0): CK, the commands,
// the banks, DQ, DQS and DM; clk_io_a for (X0,Y1): the address, CKE and RESET#). CK and DQS
// leave through output delays (CK_DELAY, and DQS0_DELAY and DQS1_DELAY for the two bytes'
// strobes; 25 ps a step in the suite's model, and the cell adds a delay of its own at 0).
// CK's sets when the read data comes back to the deserialisers, which sample on clk_io; a
// strobe's sets where in its byte's bits the memory takes a write. Both are found on the analyser (README.md,
// "The long test"); a quarter of the memory's clock for both gave twenty times the errors of
// none.
//
//   CK       0,1,0,1,0,1,0,1, delayed: rises a half slot into each odd slot
//   command  slots 4, 5 and 6: CK's rise in slot 5 takes it; the other slots are a NOP
//   write    DQS low in slots 13 and 14, toggling 1,0,... in 15 to 22 (its first rise
//            CWL = 5 memory clocks after the command's, both delayed), low in 23, then let
//            go; DQ's 8 bits in slots 15 + WRITE_SHIFT on, driven a slot either side; ODT
//            high in slots 4 to 27, for the memory's termination (the controller's RTT_NOM)
//   read     the bits of all 16 pins in the last two clocks of the logic make a window of
//            16 slots; a burst is taken from it at the pin's read_shift (0 to 8), read_latency clocks
//            after the read's command
//
// The read side is found by a calibration (each pin's read_shift and delay, and read_latency, come
// in from outside). Data word bit 16 * beat + pin is pin `pin` in beat `beat`, both ways.

`default_nettype none

module ddr3_phy #(
    parameter WRITE_SHIFT = 0,          // slots, if the memory takes DQ elsewhere than planned
    parameter [6:0] CK_DELAY = 7'd0,    // steps
    parameter [6:0] DQS0_DELAY = 7'd0,  // steps, DQ 0 to 7
    parameter [6:0] DQS1_DELAY = 7'd0,  // steps, DQ 8 to 15
    // which output delays the sweep's dqs_move and dqs_load_n move: 0 the strobes', 1 CK's
    parameter SWEEP_CK = 0,
    parameter [6:0] IN_DELAY = 7'd0     // the reads' delay that delay_load_n loads
) (
    input  wire         clk,            // the logic, 100 MHz
    input  wire         clk_io,         // the memory clock, 400 MHz, region (X0,Y0)
    input  wire         clk_io_a,       // the same, region (X0,Y1)
    input  wire         rst,

    // from the controller, one command a clock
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
    output reg  [127:0] rddata = 128'd0,

    // the read side's settings, from a calibration
    // each pin's slot of the window where a burst begins, 0 to 8: pins' deserialisers may
    // begin their words an I/O clock apart (README.md, "On a DLA-32 Plus")
    input  wire [63:0]  read_shift,
    input  wire [3:0]   read_latency,   // clocks of the logic from a RD to its data
    // a falling edge moves a byte's strobe delay a step later (with SWEEP_CK, bit 0 CK's)
    input  wire [1:0]   dqs_move,
    input  wire         dqs_load_n,     // low: the delays it moves back to where they start
    input  wire [15:0]  delay_move,     // a pulse moves the pin's delay a step
    input  wire         delay_up,
    input  wire         delay_load_n,   // low: every delay back to IN_DELAY

    // the pins
    output wire         ddr_ck_p,
    output wire         ddr_ck_n,
    output wire         ddr_cke,
    output wire         ddr_reset_n,
    output wire         ddr_cs_n,
    output wire         ddr_ras_n,
    output wire         ddr_cas_n,
    output wire         ddr_we_n,
    output wire         ddr_odt,
    output wire [2:0]   ddr_ba,
    output wire [14:0]  ddr_a,
    output wire [1:0]   ddr_dm,
    inout  wire [1:0]   ddr_dqs_p,
    inout  wire [1:0]   ddr_dqs_n,
    inout  wire [15:0]  ddr_dq
);

    // ---- a serialiser on a pin that only drives ----
    `define OUT8(name, clock, bits, pin) \
        GTP_OSERDES #(.OSERDES_MODE("OSER8"), .WL_EXTEND("FALSE"), .GRS_EN("TRUE"), .LRS_EN("TRUE"), .TSDDR_INIT(1'b0)) name ( \
            .DO(pin), .TQ(), .DI(bits), .TI(4'd0), .RCLK(clk), .SERCLK(clock), .OCLK(1'b0), .RST(rst));

    // ---- CK, through the output delay ----
    wire ck_p_raw, ck_n_raw;
    `OUT8(ck_p_out, clk_io, 8'b1010_1010, ck_p_raw)
    `OUT8(ck_n_out, clk_io, 8'b0101_0101, ck_n_raw)
    wire ck_load_n = SWEEP_CK ? dqs_load_n : 1'b1;
    wire ck_move = SWEEP_CK ? dqs_move[0] : 1'b0;
    // through buffers of their own: with the suite's inferred one, CK_DELAY did not reach the
    // bitstream (README.md, "Then the strobe sweep")
    wire ck_p_late, ck_n_late;
    GTP_IODELAY #(.DELAY_STEP(CK_DELAY), .DELAY_DEPTH(7)) ck_p_delay (
        .DO(ck_p_late), .DELAY_OB(), .DI(ck_p_raw), .LOAD_N(ck_load_n), .MOVE(ck_move),
        .DIRECTION(1'b0));
    GTP_IODELAY #(.DELAY_STEP(CK_DELAY), .DELAY_DEPTH(7)) ck_n_delay (
        .DO(ck_n_late), .DELAY_OB(), .DI(ck_n_raw), .LOAD_N(ck_load_n), .MOVE(ck_move),
        .DIRECTION(1'b0));
    GTP_OUTBUF #(.IOSTANDARD("DEFAULT"), .SLEW_RATE("FAST"), .DRIVE_STRENGTH("8")) ck_p_pin (
        .O(ddr_ck_p), .I(ck_p_late));
    GTP_OUTBUF #(.IOSTANDARD("DEFAULT"), .SLEW_RATE("FAST"), .DRIVE_STRENGTH("8")) ck_n_pin (
        .O(ddr_ck_n), .I(ck_n_late));

    // ---- commands: slots 4 to 6, a NOP in the others; the rest held the whole clock ----
    wire is_wr = !cs_n && ras_n && !cas_n && !we_n;
    wire is_rd = !cs_n && ras_n && !cas_n && we_n;

    `OUT8(cs_out, clk_io, {1'b1, {3{cs_n}}, 4'b1111}, ddr_cs_n)
    `OUT8(ras_out, clk_io, {8{ras_n}}, ddr_ras_n)
    `OUT8(cas_out, clk_io, {8{cas_n}}, ddr_cas_n)
    `OUT8(we_out, clk_io, {8{we_n}}, ddr_we_n)
    `OUT8(cke_out, clk_io_a, {8{cke}}, ddr_cke)
    `OUT8(reset_out, clk_io_a, {8{reset_n}}, ddr_reset_n)
    genvar g;
    generate
        for (g = 0; g < 3; g = g + 1) begin : bank
            `OUT8(out, clk_io, {8{ba[g]}}, ddr_ba[g])
        end
        for (g = 0; g < 15; g = g + 1) begin : address
            `OUT8(out, clk_io_a, {8{a[g]}}, ddr_a[g])
        end
        for (g = 0; g < 2; g = g + 1) begin : mask
            `OUT8(out, clk_io, 8'd0, ddr_dm[g])
        end
    endgenerate

    // ---- writes: what each slot of the coming clocks holds, and whether it is driven ----
    localparam DQS_FROM = 13;                   // the preamble's first slot
    localparam DQ_FROM = 15 + WRITE_SHIFT;      // the first bit
    // DQS's slots from the preamble on: 0,0, then 1,0 four times, then 0
    localparam [10:0] DQS_BITS = 11'b0_0101_0101_00;

    // each byte's strobe: the slots of this clock and the next three, and whether driven
    reg  [31:0] dqs_later [0:1];
    reg  [31:0] dqs_on_later [0:1];
    wire [31:0] dqs_now [0:1];
    wire [31:0] dqs_on_now [0:1];
    reg  [31:0] dq_on_later = 32'd0;
    wire [31:0] dq_on_now = dq_on_later | (is_wr ? 32'h3FF << (DQ_FROM - 1) : 32'd0);
    always @(posedge clk) dq_on_later <= dq_on_now >> 8;
    // ODT: high from a write's command for 12 of the memory's clocks, longer than ODTH8 (6) and
    // the 3 of ODTLon before its burst, and low again long before a read's data (tWTR); it only
    // acts if the controller's MR1 turns the memory's termination on
    reg  [31:0] odt_later = 32'd0;
    wire [31:0] odt_now = odt_later | (is_wr ? 32'hFF_FFFF << 4 : 32'd0);
    always @(posedge clk) odt_later <= odt_now >> 8;
    `OUT8(odt_out, clk_io, odt_now[7:0], ddr_odt)
    genvar lane;
    generate
        for (lane = 0; lane < 2; lane = lane + 1) begin : strobe_slots
            localparam FROM = DQS_FROM;
            initial begin
                dqs_later[lane] = 32'd0;
                dqs_on_later[lane] = 32'd0;
            end
            assign dqs_now[lane] = dqs_later[lane] | (is_wr ? {21'd0, DQS_BITS} << FROM : 32'd0);
            assign dqs_on_now[lane] = dqs_on_later[lane] | (is_wr ? 32'h7FF << FROM : 32'd0);
            always @(posedge clk) begin
                dqs_later[lane] <= dqs_now[lane] >> 8;
                dqs_on_later[lane] <= dqs_on_now[lane] >> 8;
            end
        end
    endgenerate

    // a tristate bit is for two slots: driven if either is
    function [3:0] off_of(input [7:0] on);
        off_of = ~{on[7] | on[6], on[5] | on[4], on[3] | on[2], on[1] | on[0]};
    endfunction

    generate
        for (g = 0; g < 4; g = g + 1) begin : strobe     // p0, p1, n0, n1
            wire out, delayed, off;
            GTP_OSERDES #(.OSERDES_MODE("OSER8"), .WL_EXTEND("FALSE"), .GRS_EN("TRUE"), .LRS_EN("TRUE"), .TSDDR_INIT(1'b1)) ser (
                .DO(out), .TQ(off), .DI(g < 2 ? dqs_now[g % 2][7:0] : ~dqs_now[g % 2][7:0]), .TI(off_of(dqs_on_now[g % 2][7:0])),
                .RCLK(clk), .SERCLK(clk_io), .OCLK(1'b0), .RST(rst));
            GTP_IODELAY #(.DELAY_STEP(g % 2 ? DQS1_DELAY : DQS0_DELAY), .DELAY_DEPTH(7)) delay (
                .DO(delayed), .DELAY_OB(), .DI(out), .LOAD_N(SWEEP_CK ? 1'b1 : dqs_load_n),
                .MOVE(SWEEP_CK ? 1'b0 : dqs_move[g % 2]), .DIRECTION(1'b0));
            if (g < 2) begin : p
                GTP_IOBUF #(.IOSTANDARD("DEFAULT"), .SLEW_RATE("FAST"), .DRIVE_STRENGTH("8"), .TERM_DDR("ON")) pin (
                    .O(), .IO(ddr_dqs_p[g]), .I(delayed), .T(off));
            end else begin : n
                GTP_IOBUF #(.IOSTANDARD("DEFAULT"), .SLEW_RATE("FAST"), .DRIVE_STRENGTH("8"), .TERM_DDR("ON")) pin (
                    .O(), .IO(ddr_dqs_n[g-2]), .I(delayed), .T(off));
            end
        end
    endgenerate

    // ---- DQ: the write's bits into the coming slots, and the reads' bits out ----
    reg  [127:0] window_prev = 128'd0;          // last clock's 8 slots of every pin
    wire [127:0] window_now;                    // this clock's: pin * 8 + slot
    generate
        for (g = 0; g < 16; g = g + 1) begin : data
            // this pin's bits of the burst, beat 0 first
            wire [7:0] burst = {wrdata[112 + g], wrdata[96 + g], wrdata[80 + g], wrdata[64 + g],
                                wrdata[48 + g], wrdata[32 + g], wrdata[16 + g], wrdata[g]};
            reg  [31:0] later = 32'd0;
            wire [31:0] now = later | (is_wr ? {24'd0, burst} << DQ_FROM : 32'd0);
            always @(posedge clk) later <= now >> 8;

            wire out, off, in, delayed;
            GTP_OSERDES #(.OSERDES_MODE("OSER8"), .WL_EXTEND("FALSE"), .GRS_EN("TRUE"), .LRS_EN("TRUE"), .TSDDR_INIT(1'b1)) ser (
                .DO(out), .TQ(off), .DI(now[7:0]), .TI(off_of(dq_on_now[7:0])),
                .RCLK(clk), .SERCLK(clk_io), .OCLK(1'b0), .RST(rst));
            GTP_IOBUF #(.IOSTANDARD("DEFAULT"), .SLEW_RATE("FAST"), .DRIVE_STRENGTH("8"), .TERM_DDR("ON")) pin (
                .O(in), .IO(ddr_dq[g]), .I(out), .T(off));
            GTP_IODELAY #(.DELAY_STEP(IN_DELAY), .DELAY_DEPTH(7)) delay (
                .DO(delayed), .DELAY_OB(), .DI(in), .LOAD_N(delay_load_n), .MOVE(delay_move[g]),
                .DIRECTION(!delay_up));
            GTP_ISERDES #(.ISERDES_MODE("IDES8"), .GRS_EN("TRUE"), .LRS_EN("TRUE")) des (
                .DI(delayed), .ICLK(1'b0), .DESCLK(clk_io), .RCLK(clk), .WADDR(3'd0), .RADDR(3'd0),
                .RST(rst), .DO(window_now[g*8 +: 8]));
        end
    endgenerate

    // ---- reads: when each burst is due, and where in the window it lies ----
    reg [15:0] reads = 16'd0;                   // bit k: a RD k + 1 clocks ago
    reg [63:0] shift = 64'd0;
    integer pin, beat;
    reg [15:0] slots;
    always @(posedge clk) begin
        reads <= {reads[14:0], is_rd};
        window_prev <= window_now;
        rdvalid <= reads[read_latency];
        for (pin = 0; pin < 16; pin = pin + 1) begin
            shift[pin*4 +: 4] <= read_shift[pin*4 +: 4] > 4'd8 ? 4'd8 : read_shift[pin*4 +: 4];
            slots = {window_now[pin*8 +: 8], window_prev[pin*8 +: 8]};
            for (beat = 0; beat < 8; beat = beat + 1)
                rddata[16*beat + pin] <= (slots >> shift[pin*4 +: 4]) >> beat;
        end
    end

    `undef OUT8

endmodule

`default_nettype wire
