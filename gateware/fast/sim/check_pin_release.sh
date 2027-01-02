#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
#
# Checks the window that pulls the input pins low once (rtl/pin_release.v), and that the testbench
# finds the faults planted in copies of it: a window too long, one that stays open, a second one.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

run() { # the module's file, parameters, plusargs
    iverilog -g2005 -s release_tb $2 -o "$work/sim" "$1" "$here/release_tb.v"
    vvp -n "$work/sim" $3 | grep -E '^(PASS|FAIL)' || echo "FAIL: no answer"
}
good() {
    local said; said="$(run "$here/../rtl/pin_release.v" "$1" "$2")"
    echo "${1:-usual} ${2:-}: $said"
    [[ "$said" == PASS* ]] || exit 1
}
planted() { # name, sed expression, plusargs
    sed -e "$2" "$here/../rtl/pin_release.v" > "$work/planted.v"
    if cmp -s "$work/planted.v" "$here/../rtl/pin_release.v"; then echo "planted $1: nothing changed"; exit 1; fi
    local said; said="$(run "$work/planted.v" "" "$3")"
    echo "planted, $1: $said"
    [[ "$said" == FAIL* && "$said" != *"no answer"* ]] || exit 1
}

for own in 25.0 33.0 50.0 70.0 100.0; do good "-Prelease_tb.OWN_HALF=$own" ""; done
for window in 5 500 5000; do good "-Prelease_tb.WINDOW=$window" ""; done
for how in +stop50 +stopown +noown +shaky; do good "" "$how"; done
planted "a window twice as long" 's/localparam END = .*/localparam END = SETTLE + WAIT + 2 * WINDOW;/' ""
planted "the count is not ended" 's/open <= .*/open <= at >= SETTLE + WAIT;/' ""
planted "always on" 's/assign low = .*/assign low = 1;/' ""
planted "without the permit, the clock stopped" 's/assign low = .*/assign low = open;/' "+stop50"
planted "again when the clocks were unsteady" 's/if (at < SETTLE)/if (at < SETTLE || !steady_seen[1])/' ""
echo "pin_release: all right"
