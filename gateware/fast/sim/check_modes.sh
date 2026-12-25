#!/bin/bash
# SPDX-License-Identifier: Apache-2.0
#
# Checks the modes and their one divider (rtl/fast_modes.v, rtl/fast_divide.v) on their own
# against the rule sample by sample (sim/modes_tb.v), and that the check finds a fault: copies of
# the two files with one thing wrong must fail it. Needs only Icarus Verilog (iverilog, vvp) on the
# path. check.sh runs it first. Run from the repository's root:
#
#   bash gateware/fast/sim/check_modes.sh
#
# What it writes goes under target/fast-sim, which git does not keep.
set -e
work=target/fast-sim
mkdir -p "$work"

run() { # pattern, fast_divide.v, fast_modes.v
    iverilog -g2005 -P modes_tb.PATTERN="$1" -o "$work/modes_tb.vvp" gateware/fast/sim/modes_tb.v "$2" "$3" \
        || return 1
    vvp -n "$work/modes_tb.vvp" | grep -E "^(PASS|FAIL)" || echo "FAIL: it said neither PASS nor FAIL"
}

divide=gateware/fast/rtl/fast_divide.v
modes=gateware/fast/rtl/fast_modes.v
for pattern in 0 1; do
    result=$(run "$pattern" "$divide" "$modes")
    echo "the modes on their own: $result"
    case "$result" in PASS*) ;; *) exit 1 ;; esac
done

# a fault: what it is, the file, and the text it replaces
fault() {
    copy="$work/fault_$(basename "$2")"
    text=$(cat "$2")
    changed=${text/"$3"/"$4"}
    [ "$changed" != "$text" ] || { echo "FAIL: the fault \"$1\" is not in $2 any more"; exit 1; }
    printf '%s\n' "$changed" > "$copy"
    if [ "$2" = "$divide" ]; then result=$(run 0 "$copy" "$modes"); else result=$(run 0 "$divide" "$copy"); fi
    echo "with a fault, $1: $result"
    case "$result" in "FAIL: a "*) ;; *) echo "FAIL: the check did not find it"; exit 1 ;; esac
}
fault "divide 3 goes on a nanosecond late" "$divide" "next[2:0] + 3'd1" "next[2:0] + 3'd2"
fault "divides 4 to 7 lose the second sample of a clock" "$divide" "second[3] ? 4'd1 : 4'd2" "4'd1"
fault "slot 2 takes the wrong time at divide 3" "$divide" "{2'b11, next[0]}" "3'd6"
fault "the word starts again with every clock" "$modes" "{fill, 2'b00}" "5'd0"
fault "the folds begin a clock late" "$modes" "(folded || active_before)" "active_before"
fault "slot 1 has the lanes of slot 0" "$modes" "samples[32*s +: 32]" "samples[32*(s == 1 ? 0 : s) +: 32]"
fault "a lane that is not in use is let through" "$modes" "beside & used_bits" "beside"
fault "the lanes in use of 16 channels as at 8" "$modes" "{2{used[15:0]}}" "{4{used[7:0]}}"
fault "the lanes in use of a fold as at 4" "$modes" "{16{used[1:0]}}" "{8{used[3:0]}}"
