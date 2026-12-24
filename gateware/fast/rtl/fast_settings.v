// SPDX-License-Identifier: Apache-2.0
//
// The settings frames of the fast design (issue #241; devices/fnirsi-dla/docs/packed-stream.md,
// "Settings frames"; the reference is devices/fnirsi-dla/protocol, `settings`), and the status
// words that say which of them are in force (`design::status`). The stream core hands every frame
// of the MCU to this as its receiver gives it (stream_core.v, FRAMES = 1), and sends the status
// after the design's report. All of it runs on the link's clock, which the MCU gives.
//
// A frame takes effect as a whole, a few clocks after its end, and only if its CRC is right, its
// settings version is ours, it has all its words and every value is one the reference takes.
// Until then its words are in a shadow: for the trigger table the half of a RAM that is not in
// force, for the outputs registers. A frame that is not taken changes nothing but `refused`. That
// counts the frames with a wrong CRC, the ones with free bits nobody knows, and the ones for a
// part this build does not have (TRIGGER, OUTPUTS, LIGHT = 0): what a design does not report, it
// does not confirm. Words past a frame's own are ignored.
//
// The start (free bits 1) is the core's; of it only the nonce in word 11 is kept here, 0 from a
// start of fewer words. Stop (2) and describe (3) are the core's too.
//
// To another clock: `outputs_new` turns over with each outputs frame taken, one clock after its
// values, which then stand until the next frame; the link needs longer for that than a toggle
// takes through two registers. The table is read on the reader's own clock, a word at a time, a
// clock after `table_at`; `table_bank` is the half in force, and holds while no table comes. The
// trigger reads it all through a capture, so a table that comes while one runs is refused.
//
// The status says how far the trigger was when the describe frame came: looked at once then, so
// that it stands still while the status goes out.

`default_nettype none

module fast_settings #(
    parameter TRIGGER = 0,          // 1: takes trigger tables (free bits 4)
    parameter OUTPUTS = 0,          // 1: takes outputs frames (5)
    parameter LIGHT = 0             // 1: takes light frames (6)
) (
    input  wire         clk,
    // hspi_receiver.v's, with 7 bits of place: a frame's payload words, then what it was
    input  wire         put,
    input  wire [6:0]   put_at,
    input  wire [31:0]  put_word,
    input  wire         done,
    input  wire         good,
    input  wire [25:0]  user,
    input  wire [10:0]  words,
    // the status, word 0 lowest; stands still while a frame of ours goes out
    output wire [32*6-1:0] status,
    // the trigger table in force, as its frame's words 0 to 68
    input  wire         table_clk,
    input  wire [6:0]   table_at,
    output wire [31:0]  table_word,
    output wire         table_bank,
    output wire         table_given,        // there is one: a table came since the design was loaded
    input  wire         table_held,         // from another clock: a capture runs, so no table is taken
    // the trigger, for the status, from another clock: 1 waits, 2 fired, 0 none in this capture;
    // and the levels completed, as a Gray code
    input  wire [1:0]   trigger_state,
    input  wire [4:0]   trigger_level,
    // the outputs in force: which are on, and for each its period and high time (28 bits each)
    output wire         outputs_new,
    output wire         outputs_align,
    output wire [3:0]   outputs_on,
    output wire [111:0] outputs_period,
    output wire [111:0] outputs_high,
    // the light's base state, and whether a frame ever said one
    output wire [1:0]   light,
    output wire         light_given
);
    localparam [7:0] VERSION = 8'd1;

    // ---- the words, a clock later: the way from the receiver is long at 120 MHz ----
    reg         in_put = 1'b0;
    reg  [6:0]  in_at = 7'd0;
    reg  [31:0] in_word = 32'd0;
    always @(posedge clk) begin
        in_put <= put;
        in_at <= put_at;
        in_word <= put_word;
    end

    // word 0, and the start's word 11
    reg         version_right = 1'b0;
    reg  [7:0]  middle = 8'd0;          // word 0's bits 15:8
    reg  [15:0] nonce = 16'd0;
    reg  [15:0] start_nonce = 16'd0;
    always @(posedge clk) begin
        if (in_put && in_at == 7'd0) begin
            version_right <= in_word[7:0] == VERSION;
            middle <= in_word[15:8];
            nonce <= in_word[31:16];
        end
        if (in_put && in_at == 7'd11) start_nonce <= in_word[31:16];
    end

    // ---- the frame's end: three clocks later, when its last word has been looked at ----
    reg  [3:0]  ended = 4'd0;
    reg         crc_right = 1'b0;
    reg  [2:0]  kind = 3'd0;            // its free bits, 0 for ones that nobody knows
    reg  [10:0] length = 11'd0;
    always @(posedge clk) begin
        ended <= {ended[2:0], done};
        if (done) begin
            crc_right <= good;
            kind <= user[25:3] == 23'd0 ? user[2:0] : 3'd0;
            length <= words;
        end
    end
    wire        table_right, outputs_right, light_right;    // each part's own say, below
    reg         right = 1'b0;           // the frame is one that is taken
    always @(posedge clk) begin
        case (kind)
            3'd1, 3'd2, 3'd3: right <= crc_right;
            3'd4: right <= crc_right && table_right;
            3'd5: right <= crc_right && outputs_right;
            3'd6: right <= crc_right && light_right;
            default: right <= 1'b0;
        endcase
    end
    wire        take = ended[3] && right;

    // ---- the trigger table ----
    wire [15:0] table_nonce;
    wire [31:0] trigger_word;           // the status word
    generate
        if (TRIGGER != 0) begin : trigger
            reg  [31:0] ram [0:255];    // two tables of up to 69 words, a half each
            reg         bank = 1'b0;
            reg         given = 1'b0;
            reg  [15:0] nonce_here = 16'd0;
            reg  [31:0] read = 32'd0;
            // what a word has wrong, a clock after it: a count of 0, for each of its four levels,
            // and a code no condition has; and whether its levels are ones the table has
            reg  [3:0]  no_count = 4'd0;
            reg         no_code = 1'b0;
            reg  [3:0]  counted = 4'd0;
            reg         coded = 1'b0;
            reg         wrong = 1'b0;
            wire        levels_right = middle[4:0] != 5'd0 && middle[4:0] <= 5'd16 && middle[7:5] == 3'd0;
            wire [6:0]  condition = in_at - 7'd5;
            wire [7:0]  code_wrong;     // 6 to 15
            genvar      n;
            for (n = 0; n < 8; n = n + 1) begin : code
                assign code_wrong[n] = in_word[4 * n + 3] || in_word[4 * n + 2 -: 2] == 2'b11;
            end
            integer     byte_at;
            always @(posedge clk) begin
                if (in_put) ram[{!bank, in_at}] <= in_word;
                for (byte_at = 0; byte_at < 4; byte_at = byte_at + 1) begin
                    no_count[byte_at] <= in_word[8 * byte_at +: 8] == 8'd0;
                    counted[byte_at] <= in_put && in_at >= 7'd1 && in_at <= 7'd4
                                        && 4 * (in_at - 7'd1) + byte_at < middle[4:0];
                end
                no_code <= code_wrong != 8'd0;
                coded <= in_put && in_at >= 7'd5 && condition[6:2] < middle[4:0];
                if (in_put && in_at == 7'd0) wrong <= 1'b0;
                else if ((counted & no_count) != 4'd0 || coded && no_code) wrong <= 1'b1;
                if (take && kind == 3'd4) begin
                    bank <= !bank;
                    nonce_here <= nonce;
                    given <= 1'b1;
                end
            end
            // the trigger's state, and whether a capture runs, on this clock
            reg  [1:0]  held_met = 2'b00;
            reg  [6:0]  state_met = 7'd0, state_here = 7'd0, state_said = 7'd0;
            always @(posedge clk) begin
                held_met <= {held_met[0], table_held};
                state_met <= {trigger_state, trigger_level};
                state_here <= state_met;
                if (take && kind == 3'd3) state_said <= state_here;
            end
            wire [4:0]  level = {state_said[4], ^state_said[4:3], ^state_said[4:2], ^state_said[4:1],
                                 ^state_said[4:0]};
            assign trigger_word = {19'd0, level, 6'd0, state_said[6:5]};
            assign table_given = given;
            always @(posedge table_clk) read <= ram[{bank, table_at}];
            assign table_right = version_right && levels_right && !wrong && !held_met[1]
                                 && length >= {4'd0, middle[4:0], 2'b00} + 11'd5;
            assign table_word = read;
            assign table_bank = bank;
            assign table_nonce = nonce_here;
        end else begin : no_trigger
            assign table_right = 1'b0;
            assign table_word = 32'd0;
            assign table_bank = 1'b0;
            assign table_given = 1'b0;
            assign trigger_word = 32'd0;
            assign table_nonce = 16'd0;
        end
    endgenerate

    // ---- the outputs ----
    wire [15:0] outputs_nonce;
    generate
        if (OUTPUTS != 0) begin : outputs
            reg  [223:0] shadow = 224'd0;   // for each output its period, then its high time
            reg  [223:0] force_here = 224'd0;
            reg  [31:0]  before = 32'd0;    // the word before: an output's period, at its high time
            reg          on_before = 1'b0;
            reg          pair = 1'b0;       // a clock ago an output's high time came
            reg          too_high = 1'b0;
            reg          no_period = 1'b0;
            reg          too_long = 1'b0;
            reg          wrong = 1'b0;
            reg          new_here = 1'b0;
            reg          taken = 1'b0;
            reg          align = 1'b0;
            reg  [3:0]   on = 4'd0;
            reg  [15:0]  nonce_here = 16'd0;
            wire [6:0]   value = in_at - 7'd1;  // 0 to 7: the frame's words 1 to 8
            always @(posedge clk) begin
                if (in_put) before <= in_word;
                if (in_put && in_at != 7'd0 && in_at <= 7'd8) shadow[28 * value[2:0] +: 28] <= in_word[27:0];
                pair <= in_put && in_at != 7'd0 && in_at <= 7'd8 && value[0];
                too_high <= in_word > before;
                too_long <= before[31:28] != 4'd0;
                no_period <= before == 32'd0 && middle[{1'b0, value[2:1]}];
                if (in_put && in_at == 7'd0) wrong <= 1'b0;
                else if (pair && (too_high || too_long || no_period)) wrong <= 1'b1;
                taken <= take && kind == 3'd5;
                if (take && kind == 3'd5) begin
                    force_here <= shadow;
                    on <= middle[3:0];
                    align <= middle[4];
                    nonce_here <= nonce;
                end
                if (taken) new_here <= !new_here;
            end
            genvar n;
            for (n = 0; n < 4; n = n + 1) begin : each
                assign outputs_period[28 * n +: 28] = force_here[56 * n +: 28];
                assign outputs_high[28 * n +: 28] = force_here[56 * n + 28 +: 28];
            end
            assign outputs_right = version_right && !wrong && length >= 11'd9;
            assign outputs_new = new_here;
            assign outputs_align = align;
            assign outputs_on = on;
            assign outputs_nonce = nonce_here;
        end else begin : no_outputs
            assign outputs_right = 1'b0;
            assign outputs_new = 1'b0;
            assign outputs_align = 1'b0;
            assign outputs_on = 4'd0;
            assign outputs_period = 112'd0;
            assign outputs_high = 112'd0;
            assign outputs_nonce = 16'd0;
        end
    endgenerate

    // ---- the light ----
    generate
        if (LIGHT != 0) begin : light_states
            reg  [1:0]  state = 2'd0;
            reg         given = 1'b0;
            always @(posedge clk) begin
                if (take && kind == 3'd6) begin
                    state <= middle[1:0];
                    given <= 1'b1;
                end
            end
            assign light_right = version_right && length >= 11'd1 && middle[3:0] <= 4'd3;
            assign light = state;
            assign light_given = given;
        end else begin : no_light
            assign light_right = 1'b0;
            assign light = 2'd0;
            assign light_given = 1'b0;
        end
    endgenerate

    // ---- the start's nonce, what was refused ----
    reg  [15:0] start_here = 16'd0;
    reg  [31:0] refused = 32'd0;
    always @(posedge clk) begin
        if (take && kind == 3'd1) start_here <= length >= 11'd12 ? start_nonce : 16'd0;
        if (ended[3] && !right) refused <= refused + 32'd1;
    end

    // ---- the status words ----
    wire [31:0] mark = 32'h4453_0000;
    wire [31:0] nonces = {table_nonce, start_here};
    wire [31:0] outputs_word = {12'd0, outputs_on, outputs_nonce};
    reg  [31:0] all = 32'd0;            // the XOR of the words before it
    always @(posedge clk) all <= mark ^ nonces ^ outputs_word ^ trigger_word ^ refused;
    assign status = {all, refused, trigger_word, outputs_word, nonces, mark};

endmodule

`default_nettype wire
