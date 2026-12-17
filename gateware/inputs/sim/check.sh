#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
#
# Checks the inputs design in Icarus Verilog, in sweep mode and plain. The stream design's
# core it is built on has its own check (gateware/stream/sim/check.sh).
set -euo pipefail
cd "$(dirname "$0")/../../.."
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
status=0
# By the parameters, sweeping and not; then by a start's word: duty 300 with the sign 0 and the
# outputs off, duty 1,500 with the sign 1 and the outputs on, and a sweep.
for run in "1 0 0" "0 0 0" "0 1 0x12C" "0 1 0x1DDC" "0 1 0x2000"; do
    set -- $run
    iverilog -g2005 -P inputs_tb.SWEEP=$1 -P inputs_tb.GIVEN=$2 -P inputs_tb.SETTING=$(($3)) -o "$work/tb.vvp" \
        gateware/inputs/sim/inputs_tb.v gateware/inputs/rtl/inputs_top.v gateware/inputs/rtl/inputs_sampler.v gateware/stream/rtl/sample_clock.v gateware/stream/rtl/sample_window.v gateware/stream/rtl/stream_core.v \
        gateware/send/rtl/hspi_sender.v gateware/hear/rtl/hspi_receiver.v gateware/packer/rtl/packed_encoder.v
    result="$(vvp -n "$work/tb.vvp" | grep -E "PASS|FAIL" || true)"
    echo "sweep $1, setting given $2 ($3): ${result:-FAIL: it said neither PASS nor FAIL}"
    case "$result" in PASS*) ;; *) status=1 ;; esac
done
exit $status
