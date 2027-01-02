#!/bin/bash
# SPDX-License-Identifier: Apache-2.0
#
# Checks the trigger's gate (rtl/trigger_gate.v) between the modes and the trigger in a simulator
# (sim/gate_tb.v): every mode, the trigger's sample at every place in a word; then that a fault is
# found, in copies of the gate with one thing wrong. Needs only Icarus Verilog (iverilog, vvp) on
# the path. check.sh runs it. Run from the repository's root:
#
#   bash gateware/fast/sim/check_gate.sh
#
# What it writes goes under target/fast-sim, which git does not keep.
set -e
work=target/fast-sim
mkdir -p "$work"
gate=gateware/fast/rtl/trigger_gate.v

run() { # the gate's source
    iverilog -g2005 -s gate_tb -o "$work/gate.vvp" gateware/fast/sim/gate_tb.v "$1" \
        gateware/fast/rtl/fast_trigger.v gateware/fast/rtl/fast_modes.v gateware/fast/rtl/fast_divide.v \
        || { echo "FAIL: it does not compile"; return; }
    vvp -n "$work/gate.vvp" | grep -E "^(PASS|FAIL)" || echo "FAIL: it said neither PASS nor FAIL"
}

said=$(run "$gate")
echo "the trigger's gate: $said"
case "$said" in PASS*) ;; *) exit 1 ;; esac

# and that no earlier match is shown before the trigger's mark, also right after arming
iverilog -g2005 -s early_tb -o "$work/early.vvp" gateware/fast/sim/early_tb.v "$gate" \
    gateware/fast/rtl/fast_trigger.v gateware/fast/rtl/fast_modes.v gateware/fast/rtl/fast_divide.v \
    || { echo "FAIL: early_tb does not compile"; exit 1; }
said=$(vvp -n "$work/early.vvp" | grep -E "^(PASS|FAIL)" || echo "FAIL: it said neither PASS nor FAIL")
echo "no match before the mark: $said"
case "$said" in PASS*) ;; *) exit 1 ;; esac

# a fault: what it is, the text it replaces and with what
fault() {
    local text changed said
    text=$(cat "$gate")
    changed=${text/"$2"/"$3"}
    [ "$changed" != "$text" ] || { echo "FAIL: the fault \"$1\" is not in $gate any more"; exit 1; }
    printf '%s\n' "$changed" > "$work/gate_fault.v"
    said=$(run "$work/gate_fault.v")
    echo "with a fault, $1: $said"
    case "$said" in "FAIL: it "*) exit 1 ;; FAIL*) ;; *) echo "FAIL: the check did not find it"; exit 1 ;; esac
}
fault "the cut a word early" "part_here && given == ahead" "part_here && given == ahead - 8'd1"
fault "one word fewer before the trigger" "back[10:0];" "back[10:0] + 11'd1;"
fault "a read from before the capture" "early ? 11'd0 : back" "1'b0 ? 11'd0 : back"
fault "a long capture taken for a short one" "!lapped && back[11]" "back[11]"
fault "it looks only from 250 words on" "sample_bits)) - KEPT;" "sample_bits));"
fault "a sample of one bit on an odd place" "shift <= bit_at[4:0]" "shift <= {bit_at[4:1], 1'b0}"
fault "a word in every clock" "(beat != 4'd15 || crowded)" "1'b1"
fault "a ring that fills up" "waiting >= 11'd768" "1'b0"
fault "a word read before it came" "write_at != read_at" "1'b1"
fault "the first word of a capture is the last one's" "primed <= active && (" "primed <= ("
fault "the words of the last capture count" "if (!active) write_at <= 11'd0;" "if (1'b0) write_at <= 11'd0;"
fault "a stop at the trigger's word loses the cut" "part_here && (active || !gated)" "part_here"
fault "words before the trigger" "gated ? active && entry_here && primed : low_here" "gated ? active && entry_here && primed || taken : low_here"
echo "PASS: the trigger's gate, and every fault is found"
