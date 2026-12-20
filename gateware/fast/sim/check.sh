#!/bin/bash
# SPDX-License-Identifier: Apache-2.0
#
# Runs the fast design in a simulator (sim/fast_tb.v), without and with the memory
# (sim/memory_stand_in.v), and hands the blocks of the test pattern to the reference decoder,
# which checks every sample (README.md). Needs cargo and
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
memory_files=(gateware/fast/sim/memory_stand_in.v gateware/memory/rtl/ddr3_fifo.v gateware/memory/sim/ddr3_model.v)
# the test pattern and the inputs, each without and with the memory
for run in "1 0" "0 0" "1 1" "0 1"; do
    set -- $run
    pattern=$1
    memory=$2
    extra=()
    [ "$memory" = 1 ] && extra=("${memory_files[@]}")
    iverilog -g2005 -P fast_tb.PATTERN=$pattern -P fast_tb.MEMORY=$memory -o "$work/tb.vvp" "${files[@]}" "${extra[@]}"
    hex=blocks$pattern$memory.hex
    output=$(cd "$work" && vvp -n tb.vvp +blocks=$hex)
    echo "$output" | grep -E "^(part|the memory|PASS|FAIL)" || true
    result=$(echo "$output" | grep -E "^(PASS|FAIL)" || true)
    echo "$([ "$pattern" = 1 ] && echo "the test pattern" || echo "the inputs, through the lane map")$([ "$memory" = 1 ] && echo ", with the memory"): ${result:-FAIL: it said neither PASS nor FAIL}"
    case "$result" in PASS*) ;; *) exit 1 ;; esac
    if [ "$pattern" = 1 ]; then
        # the reference decoder: every sample, and the drops the design said
        said=$(cargo run -q -p logica-fnirsi-dla-protocol --example stream_check -- "$work/$hex")
        echo "$said"
        dropped=$(echo "$result" | sed -E 's/.*said ([0-9]+) samples dropped.*/\1/')
        case "$said" in PASS*", $dropped dropped by the design and said so, 8 channels") ;;
            *) echo "FAIL: the decoder does not find the $dropped dropped samples the blocks say"; exit 1 ;;
        esac
    fi
done
