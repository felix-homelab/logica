#!/bin/bash
# SPDX-License-Identifier: Apache-2.0
#
# Runs the trigger (rtl/fast_trigger.v) behind the divider in a simulator (sim/trigger_tb.v) over
# the protocol crate's cases (`trigger_vectors`: the directed ones and random tables, other ones at
# each divide), and has the reference check the sample it fired on (`trigger_check`); then checks
# that a fault is found, in copies with one thing wrong. Needs cargo and Icarus Verilog (iverilog,
# vvp) on the path. check.sh runs it. Run from the repository's root:
#
#   bash gateware/fast/sim/check_trigger.sh
#
# What it writes goes under target/fast-sim, which git does not keep.
set -e
work=target/fast-sim
mkdir -p "$work"
trigger=gateware/fast/rtl/fast_trigger.v
example() { cargo run -q -p logica-fnirsi-dla-protocol --example "$@"; }

run() { # the source, the divide
    iverilog -g2005 -s trigger_tb -P trigger_tb.DIVIDE="$2" -o "$work/trigger.vvp" \
        gateware/fast/sim/trigger_tb.v "$1" gateware/fast/rtl/fast_divide.v \
        || { echo "FAIL: it does not compile"; return; }
    vvp -n "$work/trigger.vvp" "+vectors=$work/vectors.hex" "+fired=$work/fired.txt" | grep -E "^(PASS|FAIL)" \
        || echo "FAIL: it said neither PASS nor FAIL"
}

# a divide, how many random tables, and their seed
for run in "1 200 1" "2 200 2" "3 100 3" "5 60 5" "8 60 8" "25 30 25"; do
    set -- $run
    example trigger_vectors "$work" "$2" "$3" >/dev/null
    said=$(run "$trigger" "$1")
    echo "the trigger: $said"
    case "$said" in PASS*) ;; *) exit 1 ;; esac
    said=$(example trigger_check "$work/vectors.hex" "$work/fired.txt")
    echo "  the reference: $said"
    case "$said" in PASS*) ;; *) exit 1 ;; esac
done

# a fault: what it is, the text it replaces and with what; at 1 GS/s
example trigger_vectors "$work" 100 1 >/dev/null
fault() {
    local text changed said
    text=$(cat "$trigger")
    changed=${text/"$2"/"$3"}
    [ "$changed" != "$text" ] || { echo "FAIL: the fault \"$1\" is not in $trigger any more"; exit 1; }
    printf '%s\n' "$changed" > "$work/trigger_fault.v"
    said=$(run "$work/trigger_fault.v" 1)
    echo "with a fault, $1: $said"
    case "$said" in "FAIL: case "*|"FAIL: the buffer "*) ;; *) echo "FAIL: the check did not find it"; exit 1 ;; esac
}
fault "a level goes on from the sample that completed the one before" "(8'd1 << s) - 8'd1" "(8'd2 << s) - 8'd1"
fault "a level goes on from the next clock" "(hits_before & ((8'd1 << s) - 8'd1)) != 8'd0" "1'b0"
fault "a level goes on without going back" "else if (hit) read_at <= sum_at;" ""
fault "what is read as a level completes counts as gone back to" "read && !hit" "read"
fault "an edge across clocks is lost" "s == 0 ? before" "s == 0 ? entry_sample[0]"
fault "the sample before is the fourth at 4 samples or 8" "default: before <= entry_sample[7]" "default: before <= entry_sample[3]"
fault "a pattern that holds on into the next clock counts again" "~{match[6:0], held}" "~{match[6:0], 1'b0}"
fault "the count is one too many" "left <= table_word[8*level[1:0] +: 8]" "left <= table_word[8*level[1:0] +: 8] + 8'd1"
fault "the count forgets a clock's last sample" "left <= left - {4'd0, sum[31:28]}" "left <= left - {4'd0, sum[27:24]}"
fault "a count of more than 15 is cut" "left[7:4] == 4'd0 && " ""
fault "levels of low and high count every match" "{8{edges}} |" "8'hff |"
fault "an edge among the first inputs only is not seen as one" "fresh_edges || come != CONDITIONS && edges" "fresh_edges"
fault "it looks from a sample too early" "to_go[2:0] <= s;" "to_go[2:0] <= s + 1;"
fault "the capture's first sample has an edge" "(s != 0 || begun || !edges)" "1'b1"
fault "input 31 is not looked at" "&held_now[31:30]" "held_now[30]"
fault "the last level is left out" "table_word[11:8] - 4'd1" "table_word[11:8] - 4'd2"
fault "a stop leaves the level" "if (!active) level <= 5'd0;" "if (1'b0) level <= 5'd0;"
fault "it says the clock's first sample" "+ {13'd0, place}" ""
fault "what a level counted past its end stays" "if (come == COUNT) left <= table" "if (come == COUNT) left <= left + table"
fault "the conditions take four clocks more" "wire         read = " "reg [3:0] slow = 0; always @(posedge clk) slow <= ask != NOTHING ? 4'd4 : slow - (slow != 0); wire read = slow == 0 && "
echo "PASS: the trigger, and every fault is found"
