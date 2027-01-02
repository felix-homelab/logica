#!/bin/bash
# SPDX-License-Identifier: Apache-2.0
#
# Runs noise in every clock through the packer that sends 128 bits a clock (rtl/wide_packer.v) into the
# memory's controller on a model of 2 MB, read again at 310 MB/s (sim/wide_rate_tb.v): none of it may be
# lost in 5 ms. Then that the check finds the loss of the path the fast design has today. Needs Icarus
# Verilog on the path. Run from the repository's root; it takes about 3 minutes:
#
#   bash gateware/packer/sim/check_rate.sh
#
# What it writes goes under target/packer-rate, which git does not keep.
set -e
work=target/packer-rate
rm -rf "$work"
mkdir -p "$work"

run() { # a name, and the testbench's parameters
    local name=$1 set=()
    shift
    for parameter in "$@"; do set+=(-P "wide_rate_tb.$parameter"); done
    iverilog -g2005 -s wide_rate_tb "${set[@]}" -o "$work/$name.vvp" \
        gateware/packer/sim/wide_rate_tb.v \
        gateware/packer/rtl/{wide_packer,wide_sender,changes_blocks,changes_packer}.v \
        gateware/fast/rtl/block_fifo.v gateware/memory/rtl/ddr3_fifo.v gateware/memory/sim/ddr3_model.v
    vvp -n "$work/$name.vvp" | grep -E "^(SAID|PASS|FAIL)" > "$work/$name.said" || true
}

names=()
for width in 0 1 2 3; do
    run "width$width" WIDTH=$width &
    names+=("width$width")
done
wait
run narrow NARROW=1 MICROS=1000
for name in "${names[@]}"; do
    echo "noise, width code ${name#width}:"
    sed 's/^/    /' "$work/$name.said"
    grep -q "^PASS" "$work/$name.said" || exit 1
done
echo "with today's path:"
sed 's/^/    /' "$work/narrow.said"
grep -q "^FAIL: words were dropped" "$work/narrow.said" || { echo "FAIL: the check did not find it"; exit 1; }
echo "PASS: nothing lost at any width, and the loss of today's path is found"
