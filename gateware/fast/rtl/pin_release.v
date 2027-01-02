// SPDX-License-Identifier: Apache-2.0
//
// One short window in which the design pulls its input pins low, once after it has started
// (issue #449). An input whose wire is high when the FPGA gets its supply is held high by the pin
// from then on, before any design runs, and lets go when the pin is low for a moment.
//
// `low` is 1 for WINDOW clocks of the 50 MHz oscillator, SETTLE clocks after `steady` came and
// stayed, and never again until the FPGA loads a design anew. Nothing else reaches it: no
// command, no start of a capture, no reset.
//
// Two clocks have to agree. The window is counted on the oscillator; a permit for it is given
// and taken back on the FPGA's own oscillator, `clk_own`. So when either clock stops in the
// middle of the window, the other one ends it: the permit runs out after GUARD of its clocks
// whatever the count does. Without the permit, when `clk_own` does not run, there is no window.
// Both start as 0 from the configuration, and both counters only go up and stay at their end.

`default_nettype none

module pin_release #(
    parameter SETTLE = 50_000,      // 1 ms of a steady clock before the window
    parameter WINDOW = 50,          // 1 us
    parameter WAIT = 64,            // clocks the permit has to arrive in, or there is no window
    // clocks of clk_own, about 10 MHz: 2.5 windows and a little, so that it does not cut the
    // window short when clk_own runs at up to twice its speed
    parameter GUARD = 16 + (WAIT + WINDOW) / 2
) (
    input  wire clk_50m,
    input  wire clk_own,
    input  wire steady,             // the clocks run; may change at any time
    output wire low                 // 1: the pins are driven low
);

    localparam END = SETTLE + WAIT + WINDOW;

    reg        permit = 1'b0;      // on clk_own
    reg [1:0]  steady_seen = 2'b00;
    reg [1:0]  permit_seen = 2'b00;
    reg [23:0] at = 24'd0;         // up to 300 ms in all
    reg        asked = 1'b0;
    reg        open = 1'b0;
    always @(posedge clk_50m) begin
        steady_seen <= {steady_seen[0], steady};
        permit_seen <= {permit_seen[0], permit};
        if (at < SETTLE)
            at <= steady_seen[1] ? at + 24'd1 : 24'd0;
        else if (at == SETTLE + WAIT - 1 && !permit_seen[1])
            at <= END;
        else if (at != END)
            at <= at + 24'd1;
        asked <= at >= SETTLE;
        open <= at >= SETTLE + WAIT && at != END;
    end

    reg [1:0]  asked_seen = 2'b00;
    reg [23:0] given = 24'd0;
    always @(posedge clk_own) begin
        asked_seen <= {asked_seen[0], asked};
        if (asked_seen[1] && given != GUARD) given <= given + 24'd1;
        permit <= asked_seen[1] && given != GUARD;
    end

    assign low = open && permit;

endmodule

`default_nettype wire
