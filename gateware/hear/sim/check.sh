#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
#
# Checks the hear design in Icarus Verilog: frames from a model of the MCU's block, each echoed
# back on a credit and compared.
set -euo pipefail
cd "$(dirname "$0")/../../.."
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
iverilog -g2005 -o "$work/tb.vvp" \
    gateware/hear/sim/hear_tb.v gateware/hear/rtl/hear_top.v gateware/hear/rtl/hspi_receiver.v \
    gateware/send/rtl/hspi_sender.v
result="$(vvp -n "$work/tb.vvp" | grep -E "PASS|FAIL" || true)"
echo "${result:-FAIL: it said neither PASS nor FAIL}"
case "$result" in PASS*) ;; *) exit 1 ;; esac
