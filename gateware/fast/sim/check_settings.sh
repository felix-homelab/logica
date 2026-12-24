#!/bin/bash
# SPDX-License-Identifier: Apache-2.0
#
# Runs the settings frames on their own (rtl/fast_settings.v) in a simulator, sim/settings_tb.v:
# with every part, and with none, as the builds are so far; then that the check finds a fault, in
# copies with one thing wrong. Needs only Icarus Verilog (iverilog, vvp) on the path. check.sh runs
# it, and hands the frames to the protocol crate's readers besides. Run from the repository's root:
#
#   bash gateware/fast/sim/check_settings.sh
#
# What it writes goes under target/fast-sim, which git does not keep: settings_<takes>.log.
set -e
work=target/fast-sim
mkdir -p "$work"
settings=gateware/fast/rtl/fast_settings.v

run() { # the source, TAKES, FRAMES
    iverilog -g2005 -s settings_tb -P settings_tb.TAKES="$2" -P settings_tb.FRAMES="$3" -o "$work/settings.vvp" \
        gateware/fast/sim/settings_tb.v "$1" gateware/hear/rtl/hspi_receiver.v \
        || { echo "FAIL: it does not compile"; return; }
    (cd "$work" && vvp -n settings.vvp "+log=settings_$2.log") | grep -E "^(PASS|FAIL)" \
        || echo "FAIL: it said neither PASS nor FAIL"
}
for takes in 7 0; do
    said=$(run "$settings" $takes 3000)
    echo "the settings frames, TAKES = $takes: $said"
    case "$said" in PASS*) ;; *) exit 1 ;; esac
done

# a fault: what it is, the text it replaces and with what
mv "$work/settings_7.log" "$work/settings_7.kept"
fault() {
    local text changed said
    text=$(cat "$settings")
    changed=${text//"$2"/"$3"}
    [ "$changed" != "$text" ] || { echo "FAIL: the fault \"$1\" is not in $settings any more"; exit 1; }
    printf '%s\n' "$changed" > "$work/settings_fault.v"
    said=$(run "$work/settings_fault.v" 7 3000)
    echo "with a fault, $1: $said"
    case "$said" in *compile*|PASS*) echo "FAIL: the check did not find it"; exit 1 ;; FAIL*) ;; *) exit 1 ;; esac
}
fault "a trigger table with a wrong CRC is taken" "crc_right && table_right" "table_right"
fault "outputs with a wrong CRC are taken" "crc_right && outputs_right" "outputs_right"
fault "a light frame with a wrong CRC is taken" "crc_right && light_right" "light_right"
fault "any version is taken" "in_word[7:0] == VERSION" "1'b1"
fault "a trigger table a word too short is taken" "+ 11'd5;" "+ 11'd4;"
fault "an outputs frame a word too short is taken" "length >= 11'd9" "length >= 11'd8"
fault "a nonce from a start that has none" "length >= 11'd12 ? start_nonce : 16'd0" "start_nonce"
fault "free bits past the lowest three not looked at" "user[25:3] == 23'd0 ? user[2:0] : 3'd0" "user[2:0]"
fault "a trigger table written over the one in force" "ram[{!bank, in_at}]" "ram[{bank, in_at}]"
fault "a level that counts to 0" "(counted & no_count) != 4'd0 || coded" "coded"
fault "a condition nobody knows" "|| coded && no_code" ""
fault "17 levels" "middle[4:0] <= 5'd16" "middle[4:0] <= 5'd17"
fault "an output high for longer than its period" "too_high || " ""
fault "an output on without a period" " || no_period" ""
fault "a period longer than an output counts" "|| too_long " ""
fault "the refused frames not in the XOR" "^ trigger_word ^ refused" "^ trigger_word"
fault "a table taken while a capture runs" " && !held_met[1]" ""
fault "the status follows the trigger while it goes out" "if (take && kind == 3'd3) state_said" "state_said"
fault "the levels as their Gray code" "^state_said[4:3], " "state_said[3], "
fault "outputs taken without a word of it" "if (taken) new_here" "if (1'b0) new_here"
mv "$work/settings_7.kept" "$work/settings_7.log"
