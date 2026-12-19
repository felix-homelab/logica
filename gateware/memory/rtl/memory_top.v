// SPDX-License-Identifier: Apache-2.0
//
// The memory's bench design (README.md, "The bench design"): the DDR3 FIFO and its PHY, swept
// through the PHY's read settings by rtl/memory_sweep.v, whose report the stream core
// (gateware/stream/rtl/stream_core.v) samples on the memory's 100 MHz logic clock and sends
// to the MCU like any capture. The host reads the sweep with
// `LOGICA_WORDS=... dla_capture 100000000 ...` (README.md).
//
// With CHECK = 3 it is a capture design instead: the stream design's test pattern
// (gateware/stream/rtl/stream_top.v), its blocks through the memory's FIFO (the core's
// MEMORY = 1) or past it while it is empty (BYPASS), once memory_check has calibrated the
// reads and let go of the FIFO, and all past it before; the host checks every sample as for
// the stream design. CHECK = 4 is the long test writing and reading
// at once (memory_check.v, MIXED).

`default_nettype none

module memory_top #(
    parameter WRITE_SHIFT = 0,
    parameter IN_DELAY = 0,             // the reads' delay the sweep starts from
    parameter [14:0] RTT_NOM = 15'h0004,  // the memory's termination, 60 ohms (rtl/ddr3_fifo.v)
    // 0: sweep the read settings; 1: the long test; 2: sweep the strobes' delays; 3: the
    // stream design through the memory; 4: the long test, writing and reading at once
    parameter CHECK = 0,
    parameter HALF = 0,                 // the link's clock (stream_core): 0 120 MHz, 1 60 MHz
    // With CHECK = 3: 1: a block goes past the memory while it is empty (stream_core, BYPASS);
    // 0: every block through it, so that every capture checks the memory.
    parameter BYPASS = 1,
    // With CHECK = 3: 0: the core is never given the memory, as if it had not calibrated.
    parameter USE_MEMORY = 1
) (
    input  wire        clk_50m,
    input  wire [4:0]  from_mcu,
    output wire [3:0]  to_mcu,
    inout  wire [31:0] mcu_data,
    output wire        led_red_n,
    output wire        led_green_n,
    output wire        led_blue_n,
    output wire [3:0]  pwm_out,

    output wire        ddr_ck_p,
    output wire        ddr_ck_n,
    output wire        ddr_cke,
    output wire        ddr_reset_n,
    output wire        ddr_cs_n,
    output wire        ddr_ras_n,
    output wire        ddr_cas_n,
    output wire        ddr_we_n,
    output wire        ddr_odt,
    output wire [2:0]  ddr_ba,
    output wire [14:0] ddr_a,
    output wire [1:0]  ddr_dm,
    inout  wire [1:0]  ddr_dqs_p,
    inout  wire [1:0]  ddr_dqs_n,
    inout  wire [15:0] ddr_dq
);

    wire clk, clk_io, clk_io_a, ready, io_rst;
    memory_clocks clocks (.clk_50m(clk_50m), .clk(clk), .clk_io(clk_io), .clk_io_a(clk_io_a), .io_rst(io_rst), .ready(ready));
    wire rst = !ready;

    wire         started, wr_valid, wr_ready, rd_valid, rd_ready, rdvalid;
    wire [127:0] wr_data, rd_data, wrdata, rddata;
    wire [25:0]  used;
    wire         reset_n, cke, cs_n, ras_n, cas_n, we_n;
    wire [2:0]   ba;
    wire [14:0]  a;
    wire [3:0]   read_latency;
    wire [63:0]  read_shift;
    wire [1:0]   dqs_move;
    wire         dqs_load_n;
    wire [15:0]  delay_move;
    wire         delay_up, delay_load_n;
    wire [31:0]  report;
    // the FIFO's side the checks use; with CHECK = 3 the core's once calibrated
    wire         chk_wr_valid, chk_rd_ready, calibrated;
    wire [127:0] chk_wr_data;
    wire         core_wr_valid, core_rd_ready;
    wire [127:0] core_wr_data;
    wire         handed = CHECK == 3 && calibrated;
    assign wr_valid = handed ? core_wr_valid : chk_wr_valid;
    assign wr_data = handed ? core_wr_data : chk_wr_data;
    assign rd_ready = handed ? core_rd_ready : chk_rd_ready;
    wire [63:0]  index;
    wire [31:0]  pattern = index[10] ? index[31:0] : {index[31:10], 10'd0};

    ddr3_fifo #(.RTT_NOM(RTT_NOM)) fifo (
        .clk(clk), .rst(rst), .ready(started),
        .wr_valid(wr_valid), .wr_data(wr_data), .wr_ready(wr_ready),
        .rd_data(rd_data), .rd_valid(rd_valid), .rd_ready(rd_ready), .used(used),
        .mem_reset_n(reset_n), .mem_cke(cke), .mem_cs_n(cs_n), .mem_ras_n(ras_n),
        .mem_cas_n(cas_n), .mem_we_n(we_n), .mem_ba(ba), .mem_a(a), .mem_wrdata(wrdata),
        .mem_rdvalid(rdvalid), .mem_rddata(rddata)
    );

    ddr3_phy #(.WRITE_SHIFT(WRITE_SHIFT), .IN_DELAY(IN_DELAY)) phy (
        .clk(clk), .clk_io(clk_io), .clk_io_a(clk_io_a), .rst(io_rst),
        .reset_n(reset_n), .cke(cke), .cs_n(cs_n), .ras_n(ras_n), .cas_n(cas_n), .we_n(we_n),
        .ba(ba), .a(a), .wrdata(wrdata), .rdvalid(rdvalid), .rddata(rddata),
        .read_shift(read_shift), .read_latency(read_latency), .delay_move(delay_move),
        .delay_up(delay_up), .delay_load_n(delay_load_n), .dqs_move(dqs_move),
        .dqs_load_n(dqs_load_n),
        .ddr_ck_p(ddr_ck_p), .ddr_ck_n(ddr_ck_n), .ddr_cke(ddr_cke), .ddr_reset_n(ddr_reset_n),
        .ddr_cs_n(ddr_cs_n), .ddr_ras_n(ddr_ras_n), .ddr_cas_n(ddr_cas_n), .ddr_we_n(ddr_we_n),
        .ddr_odt(ddr_odt), .ddr_ba(ddr_ba), .ddr_a(ddr_a), .ddr_dm(ddr_dm),
        .ddr_dqs_p(ddr_dqs_p), .ddr_dqs_n(ddr_dqs_n), .ddr_dq(ddr_dq)
    );

    generate
        if (CHECK == 0) begin : swept
            wire [3:0] shift;
            assign read_shift = {16{shift}};
            assign dqs_move = 2'b00;
            assign dqs_load_n = 1'b1;
            assign calibrated = 1'b0;
            memory_sweep sweep (
                .clk(clk), .started(started),
                .wr_valid(chk_wr_valid), .wr_data(chk_wr_data), .wr_ready(wr_ready),
                .rd_data(rd_data), .rd_valid(rd_valid), .rd_ready(chk_rd_ready), .used(used),
                .read_shift(shift), .read_latency(read_latency), .delay_move(delay_move),
                .delay_up(delay_up), .delay_load_n(delay_load_n), .report(report)
            );
        end else begin : checked
            assign delay_move = 16'd0;
            assign delay_up = 1'b1;
            assign delay_load_n = 1'b1;
            memory_check #(.WRITE_SWEEP(CHECK == 2), .HAND_OVER(CHECK == 3), .MIXED(CHECK == 4)) check (
                .clk(clk), .started(started),
                .wr_valid(chk_wr_valid), .wr_data(chk_wr_data), .wr_ready(wr_ready),
                .rd_data(rd_data), .rd_valid(rd_valid), .rd_ready(chk_rd_ready), .used(used),
                .read_shift(read_shift), .read_latency(read_latency), .calibrated(calibrated),
                .dqs_move(dqs_move), .dqs_load_n(dqs_load_n), .report(report)
            );
        end
    endgenerate

    stream_core #(
        .DIVIDE(CHECK == 3 ? 100 : 1),
        .MCU_CLOCK(1),
        .HALF(HALF),
        .SETTINGS(1),
        .MEMORY(CHECK == 3),
        .BYPASS(BYPASS)
    ) core (
        .clk_50m(clk_50m),
        .clk_sample(clk),
        .clk_sample_ready(ready),
        .from_mcu(from_mcu),
        .to_mcu(to_mcu),
        .mcu_data(mcu_data),
        .led_red_n(led_red_n),
        .led_green_n(led_green_n),
        .led_blue_n(led_blue_n),
        .sample(CHECK == 3 ? pattern : report),
        .tick(),
        .index(index),
        .setting(),
        .setting_given(),
        .mem_wr_valid(core_wr_valid),
        .mem_wr_data(core_wr_data),
        .mem_wr_ready(handed && wr_ready),
        .mem_rd_valid(handed && rd_valid),
        .mem_rd_data(rd_data),
        .mem_rd_ready(core_rd_ready),
        .mem_empty(used == 0 && !rd_valid),
        .mem_ok(handed && USE_MEMORY != 0)
    );

    assign pwm_out = 4'b0000;

endmodule

`default_nettype wire
