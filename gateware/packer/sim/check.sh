#!/bin/bash
# SPDX-License-Identifier: Apache-2.0
#
# Checks packed_encoder against the reference encoder for 8, 16 and 32 channels (README.md).
# Needs cargo and Icarus Verilog (iverilog, vvp) on the path. Run from the repository's root:
#
#   bash gateware/packer/sim/check.sh
#
# What it writes goes under target/packer-sim, which git does not keep.
set -e
work=target/packer-sim
for width in 8 16 32; do
    mkdir -p "$work/$width"
    words=$(cargo run -q -p logica-fnirsi-dla-protocol --example packed_vectors -- "$width" "$work/$width")
    iverilog -g2005 -P "packed_encoder_tb.WIDTH=$width" -o "$work/$width/tb.vvp" \
        gateware/packer/sim/packed_encoder_tb.v gateware/packer/rtl/packed_encoder.v
    result=$(cd "$work/$width" && vvp tb.vvp +ops=ops.hex +blocks=blocks.hex "+total=$words" | grep -E "^(PASS|FAIL)" || true)
    echo "$width channels: ${result:-FAIL: the simulation said neither PASS nor FAIL}"
    case "$result" in PASS*) ;; *) exit 1 ;; esac
done
