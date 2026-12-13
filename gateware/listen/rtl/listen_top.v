// SPDX-License-Identifier: Apache-2.0
//
// A design for the FPGA of the FNIRSI DLA-16/32 Plus that drives none of the lines between
// the FPGA and the MCU. It is for finding out which MCU pin reaches which FPGA pin: the MCU
// pulls one line at a time and the bench reads the FPGA's pins over JTAG. FNIRSI's design
// and blink drive four of those lines, which hides them. README.md says how it is used.
//
// The light shows that the design is loaded and what it sees: a short blue flash about every
// 1.3 s while the lines are still, green for about a third of a second after any of them
// changed. The four PWM outputs are held low (off). Everything else is left alone.

`default_nettype none

module listen_top #(
    // The flash comes every 2^(TICK_BITS+2) clocks and lasts 2^(TICK_BITS-2): 1.34 s and
    // 84 ms at 50 MHz. Green lasts 2^TICK_BITS clocks after the last change: 0.34 s.
    parameter TICK_BITS = 24
) (
    input  wire        clk_50m,

    // The lines of the MCU link, every one an input here whatever it is in other designs:
    // the four the FPGA sends besides data, the five the MCU sends, and the 32 data lines.
    input  wire [3:0]  to_mcu,
    input  wire [4:0]  from_mcu,
    input  wire [31:0] mcu_data,

    // The three colours of the light. A colour is on while its pin is low.
    output wire        led_red_n,
    output wire        led_green_n,
    output wire        led_blue_n,

    // The PWM outputs P0 to P3. Held low: off.
    output wire [3:0]  pwm_out
);

    wire [40:0] lines = {to_mcu, from_mcu, mcu_data};

    // The lines have no clock in common with this design: two registers before anything
    // compares them.
    reg [40:0] lines_met = 41'd0;
    reg [40:0] lines_now = 41'd0;
    reg [40:0] lines_before = 41'd0;
    // Low for the first three clocks, until the registers above hold the pins' levels and not
    // their initial zeros.
    reg [1:0]  settled = 2'd0;
    wire       changed = (settled == 2'd3) && (lines_now != lines_before);

    // Loading the FPGA sets every register to its initial value, so no reset is needed.
    reg [TICK_BITS+1:0] counter = {(TICK_BITS + 2) {1'b0}};
    // Counts down from all ones after a change; green while it is not zero.
    reg [TICK_BITS-1:0] green_left = {TICK_BITS{1'b0}};

    always @(posedge clk_50m) begin
        lines_met    <= lines;
        lines_now    <= lines_met;
        lines_before <= lines_now;
        if (settled != 2'd3) settled <= settled + 2'd1;

        counter <= counter + 1'b1;

        if (changed) green_left <= {TICK_BITS{1'b1}};
        else if (green_left != {TICK_BITS{1'b0}}) green_left <= green_left - 1'b1;
    end

    wire green = (green_left != {TICK_BITS{1'b0}});
    // The first sixteenth of every round of the counter.
    wire flash = (counter[TICK_BITS+1:TICK_BITS-2] == 4'd0);

    assign led_red_n   = 1'b1;
    assign led_green_n = !green;
    assign led_blue_n  = !(flash && !green);

    assign pwm_out = 4'b0000;

endmodule

`default_nettype wire
