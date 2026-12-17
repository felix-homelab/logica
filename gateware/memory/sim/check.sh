#!/bin/bash
# SPDX-License-Identifier: Apache-2.0
#
# Runs the DDR3 FIFO's controller against our model of the memory, which fails on any broken
# rule of the memory's (README.md). Needs Icarus Verilog (iverilog, vvp) on the path. Run from
# the repository's root:
#
#   bash gateware/memory/sim/check.sh
#
# What it writes goes under target/memory-sim, which git does not keep.
set -e
work=target/memory-sim
mkdir -p "$work"
# three seeds, and the read data coming back sooner and later
for run in "1 6" "2 6" "3 12" "4 3"; do
    set -- $run
    iverilog -g2005 -P ddr3_fifo_tb.SEED=$1 -P ddr3_fifo_tb.READ_LATENCY=$2 -o "$work/tb.vvp" \
        gateware/memory/sim/ddr3_fifo_tb.v gateware/memory/sim/ddr3_model.v gateware/memory/rtl/ddr3_fifo.v
    out=$(cd "$work" && vvp -n tb.vvp)
    result=$(echo "$out" | grep -E "^(PASS|FAIL)" || true)
    echo "seed $1, read data after $2 clocks:"
    echo "$out" | grep -vE "^(PASS|FAIL|VCD)" | sed 's/^/  /'
    echo "  ${result:-FAIL: it said neither PASS nor FAIL}"
    case "$result" in PASS*) ;; *) exit 1 ;; esac
done
# the long test of the bench design: every bit right, one pin broken after the calibration
# and one broken from the start
for broken in 0 1 2; do
    iverilog -g2005 -P memory_check_tb.BREAK=$broken -o "$work/check.vvp" \
        gateware/memory/sim/memory_check_tb.v gateware/memory/sim/ddr3_model.v \
        gateware/memory/rtl/ddr3_fifo.v gateware/memory/rtl/memory_check.v
    out=$(cd "$work" && vvp -n check.vvp)
    result=$(echo "$out" | grep -E "^(PASS|FAIL)" || true)
    echo "long test, one pin broken: $broken"
    echo "$out" | grep -vE "^(PASS|FAIL|VCD)|finish called" | sed 's/^/  /'
    echo "  ${result:-FAIL: it said neither PASS nor FAIL}"
    case "$result" in PASS*) ;; *) exit 1 ;; esac
done
# the strobe sweep of the bench design
iverilog -g2005 -P memory_check_tb.SWEEP=1 -o "$work/sweep.vvp" \
    gateware/memory/sim/memory_check_tb.v gateware/memory/sim/ddr3_model.v \
    gateware/memory/rtl/ddr3_fifo.v gateware/memory/rtl/memory_check.v
out=$(cd "$work" && vvp -n sweep.vvp)
result=$(echo "$out" | grep -E "^(PASS|FAIL)" || true)
echo "strobe sweep:"
echo "$out" | grep -vE "^(PASS|FAIL|VCD)|finish called" | sed 's/^/  /'
echo "  ${result:-FAIL: it said neither PASS nor FAIL}"
case "$result" in PASS*) ;; *) exit 1 ;; esac
