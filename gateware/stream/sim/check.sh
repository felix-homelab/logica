#!/bin/bash
# SPDX-License-Identifier: Apache-2.0
#
# Runs the stream design in a simulator and hands the blocks it sent to the reference decoder,
# which checks every sample (README.md). Needs cargo and Icarus Verilog (iverilog, vvp) on the
# path. Run from the repository's root:
#
#   bash gateware/stream/sim/check.sh
#
# What it writes goes under target/stream-sim, which git does not keep.
set -e
work=target/stream-sim
mkdir -p "$work"
# The link on the MCU's clock: a sample every 3 clocks, and every 2 with the first credit at
# an even and at an odd clock. Then the link on the oscillator.
for run in "3 2000 1" "2 2000 1" "2 2001 1" "3 2000 0" "2 2001 0"; do
    set -- $run
    iverilog -g2005 -P stream_tb.DIVIDE=$1 -P stream_tb.START=$2 -P stream_tb.MCU_CLOCK=$3 -o "$work/tb.vvp" \
        gateware/stream/sim/stream_tb.v gateware/stream/rtl/stream_top.v gateware/stream/rtl/stream_core.v \
        gateware/send/rtl/hspi_sender.v gateware/packer/rtl/packed_encoder.v
    result=$(cd "$work" && vvp tb.vvp +blocks=blocks.hex | grep -E "^(PASS|FAIL)" || true)
    echo "a sample every $1 clocks, first credit at clock $2, link on the $([ "$3" = 1 ] && echo "MCU's clock" || echo oscillator): ${result:-FAIL: it said neither PASS nor FAIL}"
    case "$result" in PASS*) ;; *) exit 1 ;; esac
    cargo run -q -p logica-fnirsi-dla-protocol --example stream_check -- "$work/blocks.hex"
done
