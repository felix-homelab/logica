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
for sweep in 1 0; do
    iverilog -g2005 -P inputs_tb.SWEEP=$sweep -o "$work/tb.vvp" \
        gateware/inputs/sim/inputs_tb.v gateware/inputs/rtl/inputs_top.v gateware/stream/rtl/stream_core.v \
        gateware/send/rtl/hspi_sender.v gateware/packer/rtl/packed_encoder.v
    result="$(vvp -n "$work/tb.vvp" | grep -E "PASS|FAIL" || true)"
    echo "sweep $sweep: ${result:-FAIL: it said neither PASS nor FAIL}"
    case "$result" in PASS*) ;; *) status=1 ;; esac
done
exit $status
