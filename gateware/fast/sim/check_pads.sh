#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"; work="$(mktemp -d)"; trap 'rm -rf "$work"' EXIT
for x in one23:00800000 all:ffffffff; do
    top="$here/../rtl/v449_${x%%:*}_top.v"
    { echo 'module pads (input wire clk_50m, input wire ready, inout wire [31:0] input_a);'; sed -n '/#449: the input pins/,/^    endgenerate/p' "$top"; echo endmodule; } > "$work/pads.v"
    iverilog -g2005 -s pads_tb -Ppads_tb.MASK=32\'h${x##*:} -o "$work/s" "$work/pads.v" "$here/../rtl/pin_release.v" "$here/pads_tb.v"; vvp -n "$work/s" | tee "$work/o" | grep -v finish; grep -q PASS "$work/o"
done
