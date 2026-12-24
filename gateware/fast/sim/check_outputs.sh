#!/bin/bash
# SPDX-License-Identifier: Apache-2.0
#
# Runs the signal outputs (rtl/fast_outputs.v) behind the settings frames in a simulator,
# sim/outputs_tb.v; then that the check finds a fault, in copies with one thing wrong. Needs only
# Icarus Verilog (iverilog, vvp) on the path. check.sh runs it. Run from the repository's root:
#
#   bash gateware/fast/sim/check_outputs.sh
#
# What it writes goes under target/fast-sim, which git does not keep.
set -e
work=target/fast-sim
mkdir -p "$work"
outputs=gateware/fast/rtl/fast_outputs.v
settings=gateware/fast/rtl/fast_settings.v

run() { # fast_outputs.v, fast_settings.v
    iverilog -g2005 -s outputs_tb -o "$work/outputs.vvp" gateware/fast/sim/outputs_tb.v "$1" "$2" \
        gateware/hear/rtl/hspi_receiver.v || { echo "FAIL: it does not compile"; return; }
    vvp -n "$work/outputs.vvp" | grep -E "^(PASS|FAIL)" || echo "FAIL: it said neither PASS nor FAIL"
}
said=$(run "$outputs" "$settings")
echo "the outputs: $said"
case "$said" in PASS*) ;; *) exit 1 ;; esac

# a fault: what it is, the text it replaces, with what, and the file it is in if not the outputs'
fault() {
    local file text changed said
    file=${4:-$outputs}
    text=$(cat "$file")
    changed=${text//"$2"/"$3"}
    [ "$changed" != "$text" ] || { echo "FAIL: the fault \"$1\" is not in $file any more"; exit 1; }
    printf '%s\n' "$changed" > "$work/outputs_fault.v"
    if [ "$file" = "$outputs" ]; then said=$(run "$work/outputs_fault.v" "$settings")
    else said=$(run "$outputs" "$work/outputs_fault.v"); fi
    echo "with a fault, $1: $said"
    case "$said" in *compile*|*neither*|PASS*) echo "FAIL: the check did not find it"; exit 1 ;; FAIL*) ;; *) exit 1 ;; esac
}
fault "on after load" "reg  [3:0]  on_here = 4'd0;" "reg  [3:0]  on_here = 4'd1; initial begin each[0].any = 1'b1; end"
fault "a frame with a wrong CRC switches one on" "crc_right && outputs_right" "outputs_right" "$settings"
fault "a stop is taken for an outputs frame" "kind == 3'd5" "(kind == 3'd5 || kind == 3'd2)" "$settings"
fault "a start is taken for an outputs frame" "kind == 3'd5" "(kind == 3'd5 || kind == 3'd1)" "$settings"
fault "every frame starts all outputs again" "|| align)" "|| 1'b1)"
fault "align starts none again" " || align)" ")"
fault "a new period without starting again" "if (other_4) waits[n] <= 1'b1;" ""
fault "an output that is newly on goes on in an old phase" "|| !on_here[n] " ""
fault "an output that is off stays high" "quiet = !on_here[n] || " "quiet = "
fault "a period two units too long" "add_3 <= period_2 - 28'd2" "add_3 <= period_2"
fault "a high time a unit too short" "{1'b0, low_3} + 29'd1" "{1'b0, low_3} + 29'd2"
fault "the second unit as the first" "reached && least[27:0] != left" "reached"
fault "the unit after an odd period low" "left == 28'd1 ? any" "left == 28'd1 ? 1'b0"
fault "a period of one unit not told apart" "one = period_1 == 28'd1" "one = 1'b0"
fault "the period's end a clock late" "left[1:0] != 2'd3" "left[1:0] == 2'd1"
fault "begun although the next change has come" "last <= begins ? 6'd0 : {last[5:1], go[3]}" "last <= {last[5:1], go[3]}"
fault "on while the clock is not good" "on_here[n] <= 1'b0;" ""
