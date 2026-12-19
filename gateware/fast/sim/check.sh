#!/bin/bash
# SPDX-License-Identifier: Apache-2.0
#
# Runs the fast design in a simulator (sim/fast_tb.v) and hands the blocks of the test
# pattern to the reference decoder, which checks every sample (README.md). Needs cargo and
# Icarus Verilog (iverilog, vvp) on the path. Run from the repository's root:
#
#   bash gateware/fast/sim/check.sh
#
# What it writes goes under target/fast-sim, which git does not keep.
set -e
work=target/fast-sim
mkdir -p "$work"
files=(gateware/fast/sim/fast_tb.v gateware/fast/sim/fast_models.v
       gateware/fast/rtl/fast_design.v gateware/fast/rtl/fast_clocks.v gateware/fast/rtl/fast_inputs.v
       gateware/fast/rtl/fast_lanes.v gateware/fast/rtl/word_fifo.v gateware/fast/rtl/plain_blocks.v
       gateware/stream/rtl/stream_core.v gateware/stream/rtl/sample_clock.v gateware/stream/rtl/sample_window.v
       gateware/send/rtl/hspi_sender.v gateware/hear/rtl/hspi_receiver.v gateware/packer/rtl/packed_encoder.v)
for pattern in 1 0; do
    iverilog -g2005 -P fast_tb.PATTERN=$pattern -o "$work/tb.vvp" "${files[@]}"
    output=$(cd "$work" && vvp -n tb.vvp +blocks=blocks$pattern.hex)
    echo "$output" | grep -E "^(part|PASS|FAIL)" || true
    result=$(echo "$output" | grep -E "^(PASS|FAIL)" || true)
    echo "$([ "$pattern" = 1 ] && echo "the test pattern" || echo "the inputs, through the lane map"): ${result:-FAIL: it said neither PASS nor FAIL}"
    case "$result" in PASS*) ;; *) exit 1 ;; esac
    if [ "$pattern" = 1 ]; then
        # the reference decoder: every sample, and the drops the design said
        said=$(cargo run -q -p logica-fnirsi-dla-protocol --example stream_check -- "$work/blocks1.hex")
        echo "$said"
        dropped=$(echo "$result" | sed -E 's/.*said ([0-9]+) samples dropped.*/\1/')
        case "$said" in PASS*", $dropped dropped by the design and said so, 8 channels") ;;
            *) echo "FAIL: the decoder does not find the $dropped dropped samples the blocks say"; exit 1 ;;
        esac
    fi
done
