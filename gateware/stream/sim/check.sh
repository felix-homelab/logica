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
# Two with a flush after 1,024 clocks instead of 65,536. The last five with the link at its
# clock's own rate, a word in every clock, instead of half of it.
for run in "3 2000 1 16 1" "2 2000 1 16 1" "2 2001 1 16 1" "1 2000 1 16 1" "3 2000 0 16 1" "2 2001 0 16 1" "1 2001 0 16 1" "3 2000 1 10 1" "2 2001 0 10 1" \
           "3 2000 1 16 0" "2 2001 1 16 0" "1 2000 1 16 0" "3 2000 1 10 0" "1 2001 0 16 0"; do
    set -- $run
    iverilog -g2005 -P stream_tb.DIVIDE=$1 -P stream_tb.START=$2 -P stream_tb.MCU_CLOCK=$3 -P stream_tb.FLUSH_BITS=$4 -P stream_tb.HALF=$5 -o "$work/tb.vvp" \
        gateware/stream/sim/stream_tb.v gateware/stream/rtl/stream_top.v gateware/stream/rtl/sample_clock.v gateware/stream/rtl/sample_window.v gateware/stream/rtl/stream_core.v \
        gateware/send/rtl/hspi_sender.v gateware/hear/rtl/hspi_receiver.v gateware/packer/rtl/packed_encoder.v
    result=$(cd "$work" && vvp tb.vvp +blocks=blocks.hex +blocks2=blocks2.hex +blocks3=blocks3.hex +blocks4=blocks4.hex +blocks5=blocks5.hex | grep -E "^(PASS|FAIL)" || true)
    echo "a sample every $1 clocks, first credit at clock $2, link on the $([ "$3" = 1 ] && echo "MCU's clock" || echo oscillator), flush after 2^$4 clocks, a word every $([ "$5" = 0 ] && echo clock || echo "2 clocks"): ${result:-FAIL: it said neither PASS nor FAIL}"
    case "$result" in PASS*) ;; *) exit 1 ;; esac
    cargo run -q -p logica-fnirsi-dla-protocol --example stream_check -- "$work/blocks.hex"
    # with the link on the MCU's clock: the captures after the starts the MCU sent
    if [ "$3" = 1 ]; then
        cargo run -q -p logica-fnirsi-dla-protocol --example stream_check -- "$work/blocks2.hex"
        cargo run -q -p logica-fnirsi-dla-protocol --example stream_check -- "$work/blocks3.hex"
        # the two with a trigger: where they begin and where the trigger is
        window=$(cargo run -q -p logica-fnirsi-dla-protocol --example stream_check -- "$work/blocks4.hex")
        echo "$window"
        case "$window" in *"from sample 2072, the trigger at 3072"*) ;; *) echo "FAIL: not the window asked for"; exit 1 ;; esac
        window=$(cargo run -q -p logica-fnirsi-dla-protocol --example stream_check -- "$work/blocks5.hex")
        echo "$window"
        case "$window" in *"from sample 2047, the trigger at 4096"*) ;; *) echo "FAIL: not the window asked for"; exit 1 ;; esac
    fi
done
