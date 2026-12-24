#!/bin/bash
# SPDX-License-Identifier: Apache-2.0
#
# Runs the status light (rtl/fast_light.v) behind the settings frames in a simulator,
# sim/light_tb.v; then that the check finds a fault, in copies with one thing wrong. Needs only
# Icarus Verilog (iverilog, vvp) on the path. check.sh runs it. Run from the repository's root:
#
#   bash gateware/fast/sim/check_light.sh
#
# What it writes goes under target/fast-sim, which git does not keep.
set -e
work=target/fast-sim
mkdir -p "$work"
light=gateware/fast/rtl/fast_light.v
settings=gateware/fast/rtl/fast_settings.v

run() { # fast_light.v, fast_settings.v
    iverilog -g2005 -s light_tb -o "$work/light.vvp" gateware/fast/sim/light_tb.v "$1" "$2" \
        gateware/hear/rtl/hspi_receiver.v || { echo "FAIL: it does not compile"; return; }
    vvp -n "$work/light.vvp" | grep -E "^(PASS|FAIL)" || echo "FAIL: it said neither PASS nor FAIL"
}
said=$(run "$light" "$settings")
echo "the light: $said"
case "$said" in PASS*) ;; *) exit 1 ;; esac

# a fault: what it is, the text it replaces, with what, and the file it is in if not the light's
fault() {
    local file text changed said
    file=${4:-$light}
    text=$(cat "$file")
    changed=${text//"$2"/"$3"}
    [ "$changed" != "$text" ] || { echo "FAIL: the fault \"$1\" is not in $file any more"; exit 1; }
    printf '%s\n' "$changed" > "$work/light_fault.v"
    if [ "$file" = "$light" ]; then said=$(run "$work/light_fault.v" "$settings")
    else said=$(run "$light" "$work/light_fault.v"); fi
    echo "with a fault, $1: $said"
    case "$said" in *compile*|*neither*|PASS*) echo "FAIL: the check did not find it"; exit 1 ;; FAIL*) ;; *) exit 1 ;; esac
}
# each line of the table: another colour, or blinking where it should not or not where it should
fault "no frame yet blinks" "NO_FRAME  = 5'b0_1_110" "NO_FRAME  = 5'b1_1_110"
fault "no frame yet looks as ready" "NO_FRAME  = 5'b0_1_110" "NO_FRAME  = 5'b0_0_111"
fault "no frame yet is yellow" "NO_FRAME  = 5'b0_1_110" "NO_FRAME  = 5'b0_0_110"
fault "the green is on for half of the time" "GREEN_SHARE = 8'd64" "GREEN_SHARE = 8'd128"
fault "the red is dimmed too" "{lit, green_lit, lit}" "{green_lit, green_lit, lit}"
fault "USB 2 is dimmed" "USB_2     = 5'b0_0_110" "USB_2     = 5'b0_1_110"
fault "ready is dimmed" "READY     = 5'b0_0_111" "READY     = 5'b0_1_111"
fault "every state is dimmed" " || !shows[3])" ")"
fault "the dimming can be seen" "DIM_BITS = 12" "DIM_BITS = 20"
fault "off blinks blue" "OFF       = 5'b0_0_000" "OFF       = 5'b1_0_001"
fault "ready blinks" "READY     = 5'b0_0_111" "READY     = 5'b1_0_111"
fault "ready is green" "READY     = 5'b0_0_111" "READY     = 5'b0_0_010"
fault "USB 2 is green" "USB_2     = 5'b0_0_110" "USB_2     = 5'b0_0_010"
fault "a fault is yellow" "FAULT     = 5'b0_0_100" "FAULT     = 5'b0_0_110"
fault "capturing blinks" "CAPTURING = 5'b0_0_101" "CAPTURING = 5'b1_0_101"
fault "capturing is blue" "CAPTURING = 5'b0_0_101" "CAPTURING = 5'b0_0_001"
fault "waiting is steady" "WAITING   = 5'b1_0_001" "WAITING   = 5'b0_0_001"
fault "waiting is purple" "WAITING   = 5'b1_0_001" "WAITING   = 5'b1_0_101"
fault "a drop is blue" "DROPPED   = 5'b0_0_100" "DROPPED   = 5'b0_0_001"
fault "red and blue exchanged" "{led_red_n, led_green_n, led_blue_n} = dark" "{led_blue_n, led_green_n, led_red_n} = dark"
fault "on when high" "dark <= ~(" "dark <= ("
fault "capturing hides the waiting" "waits ? WAITING : capturing ? CAPTURING" "capturing ? CAPTURING : waits ? WAITING"
fault "waiting hides a drop" "red ? DROPPED : waits ? WAITING" "waits ? WAITING : red ? DROPPED"
fault "a second drop while it is red is lost" "if (lost) red_left" "if (lost && !red) red_left"
fault "red a clock too short" "red_left <= {1'b1, {TICK_BITS{1'b0}}}" "red_left <= {1'b0, {TICK_BITS{1'b1}}}"
fault "a blink twice as fast" "count[TICK_BITS] ||" "count[TICK_BITS-1] ||"
fault "the frame's state taken before one was given" "!base[2] ? NO_FRAME" "1'b0 ? NO_FRAME"
fault "the real times half as long" "TICK_BITS = 25" "TICK_BITS = 24"
fault "a light frame with a wrong CRC is taken" "crc_right && light_right" "light_right" "$settings"
fault "an outputs frame is taken for the light's" "take && kind == 3'd6" "take" "$settings"
