// SPDX-License-Identifier: Apache-2.0
//
// The four signal outputs of the fast design (issue #241; devices/fnirsi-dla/docs/packed-stream.md,
// "Settings frames", outputs): four generators in units of half a clock, 5 ns at 100 MHz, each
// with a period of 1 to 2^28 - 1 units and a high time of 0 to its period. So 1 Hz is 200,000,000
// units and 20 MHz is 10 with a true half high. No build has it in yet.
//
// **Off after load**, and off is low. What switches an output on or off is the settings that
// fast_settings.v hands over, which come from an outputs frame that was right as a whole, and
// nothing else: a start, a stop and a frame that was refused do not reach this. Nor does this
// notice that the host went away: switching the outputs off then is the firmware's (README.md,
// "The outputs").
//
// A frame always sets all four. An output it leaves as it was goes on without a step in its
// phase. One that is newly on, or whose period or high time is another, is low for the few
// clocks the change takes, then begins with its high time. With `align` all that are on begin
// again in the same clock.
//
// How: `left` counts an output's units to the end of its period, two a clock. In a clock with
// `left` units to go the first unit is high while at least `least` = period - high + 1 are left.
// A clock whose second unit is the next period's first, or whose next clock begins one, adds the
// period. The settings' registers are read one output a clock, begun by the change's synchronised
// toggle (`change`), so one subtracter and one comparison with what is in force serve all four.
// A change that comes while the last is being read is read again from the start, and no output is
// started before its values stood still.

`timescale 1ns / 1ps
`default_nettype none

module fast_outputs #(
    parameter IO_REGISTERS = 1      // 1: through GTP_OSERDES in the pins; 0: plain logic, to simulate
) (
    input  wire         clk,        // two units a clock
    input  wire         ready,      // the clock is good; low: all off, and read again after
    // fast_settings.v's, on the link's clock: `change` turns over a clock after the others, which
    // then stand until the next frame
    input  wire         change,
    input  wire         align,
    input  wire [3:0]   on,
    input  wire [111:0] period,
    input  wire [111:0] high,
    output wire [3:0]   pwm_out
);
    integer i;

    // ---- a change: which output is read, and what came of it, a stage a clock ----
    reg  [2:0]  change_met = 3'd0;
    reg         again = 1'b1;           // read once when the clock is good
    wire        begins = change_met[2] != change_met[1] || again;
    reg  [3:0]  go = 4'd0;              // the output read in this clock
    reg  [3:0]  go_1 = 4'd0, go_2 = 4'd0, go_3 = 4'd0, go_4 = 4'd0;
    reg  [6:1]  last = 6'd0;            // the clocks after the fourth, gone when a change begins
    always @(posedge clk) begin
        change_met <= {change_met[1:0], change};
        again <= 1'b0;
        go <= begins ? 4'b0001 : {go[2:0], 1'b0};
        go_1 <= go;
        go_2 <= go_1;
        go_3 <= go_2;
        go_4 <= go_3;
        last <= begins ? 6'd0 : {last[5:1], go[3]};
        if (!ready) begin
            again <= 1'b1;
            go <= 4'd0;
            last <= 6'd0;
        end
    end

    // 1: the output's words
    wire [1:0]  at = {go[3] || go[2], go[3] || go[1]};
    reg  [1:0]  at_1 = 2'd0;
    reg  [27:0] period_1 = 28'd0, high_1 = 28'd0;
    always @(posedge clk) begin
        at_1 <= at;
        for (i = 0; i < 28; i = i + 1) begin
            period_1[i] <= period[28 * at + i];
            high_1[i] <= high[28 * at + i];
        end
    end

    // 2: whether they are others than the last read; a period of one unit as two, both alike
    reg  [55:0] kept [0:3];
    initial for (i = 0; i < 4; i = i + 1) kept[i] = 56'd0;
    wire        one = period_1 == 28'd1;
    reg         other_2 = 1'b0;
    reg  [27:0] period_2 = 28'd0, high_2 = 28'd0;
    always @(posedge clk) begin
        if (go_1 != 4'd0) kept[at_1] <= {period_1, high_1};
        other_2 <= kept[at_1] != {period_1, high_1};
        period_2 <= one ? 28'd2 : period_1;
        high_2 <= one ? {26'd0, high_1[0], 1'b0} : high_1;
    end

    // 3 and 4: what the generators need of them
    reg         other_3 = 1'b0, other_4 = 1'b0;
    reg  [27:0] add_3 = 28'd0, add_4 = 28'd0;   // the period less the two units of a clock
    reg  [27:0] low_3 = 28'd0;
    reg  [28:0] least_4 = 29'd0;
    reg         any_3 = 1'b0, any_4 = 1'b0;     // high at all
    always @(posedge clk) begin
        other_3 <= other_2;
        add_3 <= period_2 - 28'd2;
        low_3 <= period_2 - high_2;
        any_3 <= high_2 != 28'd0;
        other_4 <= other_3;
        add_4 <= add_3;
        least_4 <= {1'b0, low_3} + 29'd1;
        any_4 <= any_3;
    end

    // ---- the generators ----
    reg  [3:0]  on_here = 4'd0;
    reg  [3:0]  waits = 4'd0;           // new values, not begun with them yet: low
    reg  [3:0]  first = 4'd0, second = 4'd0;    // the units of the next clock
    genvar n;
    generate
        for (n = 0; n < 4; n = n + 1) begin : each
            reg  [27:0] left = 28'd2;
            reg         begun = 1'b0;   // `left` is about to be the whole period: low
            reg  [27:0] add = 28'd0;
            reg  [28:0] least = 29'd1;
            reg         any = 1'b0;
            wire        wraps = left[27:2] == 26'd0 && left[1:0] != 2'd3;
            wire        starts = last[6] && on[n] && (waits[n] || !on_here[n] || align);
            wire        reached = least <= {1'b0, left};
            wire        quiet = !on_here[n] || waits[n] || begun;
            always @(posedge clk) begin
                if (go_4[n]) begin
                    add <= add_4;
                    least <= least_4;
                    any <= any_4;
                    if (other_4) waits[n] <= 1'b1;
                end
                // two less, and at the period's end the period more
                left <= starts ? 28'd2 : left + (wraps ? add : 28'hFFF_FFFE);
                begun <= starts;
                if (last[6]) begin
                    on_here[n] <= on[n];
                    waits[n] <= 1'b0;
                end
                first[n] <= !quiet && reached;
                second[n] <= !quiet && (left == 28'd1 ? any : reached && least[27:0] != left);
                if (!ready) begin
                    on_here[n] <= 1'b0;
                    first[n] <= 1'b0;
                    second[n] <= 1'b0;
                end
            end

            // ---- the pins ----
            if (IO_REGISTERS != 0) begin : registered
                // gives DI[0] while the clock is high and DI[1] while it is low, a clock later
                // (gateware/stream/rtl/stream_core.v, `registered`)
                GTP_OSERDES #(.OSERDES_MODE("ODDR"), .WL_EXTEND("FALSE"), .GRS_EN("TRUE"), .LRS_EN("TRUE"), .TSDDR_INIT(1'b0)) pin (
                    .DO(pwm_out[n]), .TQ(), .DI({6'd0, second[n], first[n]}), .TI(4'd0),
                    .RCLK(clk), .SERCLK(1'b0), .OCLK(1'b0), .RST(1'b0));
            end else begin : plain
                assign pwm_out[n] = clk ? first[n] : second[n];
            end
        end
    endgenerate

endmodule

`default_nettype wire
