#!/bin/bash
# SPDX-License-Identifier: Apache-2.0
#
# Checks the release design for the DLA-16 Plus (README.md, "The DLA-16 Plus"; issue #454):
#   - its input pins are the ones in devices/fnirsi-dla/docs/pinout.md, none is used twice, and every
#     other pin, which is the release's, is in the DLA-16 Plus's list there;
#   - in a simulator, the lanes read the inputs the map names, in every mode this model has and with
#     the trigger, while the 16 inputs it does not have move beside them; its report; the packed
#     blocks against the reference; and copies with one thing wrong are found
#     (sim/check_changes.sh with CHANGES_MODEL=dla16).
# Which pin is which channel is in the constraints, which a simulation does not read. Needs cargo and
# Icarus Verilog on the path. Run from the repository's root:
#
#   bash gateware/fast/sim/check_dla16.sh            all; with "pins" only the first
set -e
doc=devices/fnirsi-dla/docs/pinout.md
mine=gateware/fast/dla16/constraints.fdc
# the table under "The inputs" of the DLA-16 Plus: input, input_p, input_n, twice in a row
want=$(sed -n '/^## DLA-16 Plus/,/^## DLA-32 Plus/p' "$doc" | sed -n '/^### The inputs/,/^### The memory/p' \
    | awk -F'|' '$2 ~ /^ [0-9]+ $/ { gsub(/ /, ""); print $2, $3; print $5, $6 }' | sort -n)
got=$(sed -nE 's/^define_attribute \{p:input_a\[([0-9]+)\]\} \{PAP_IO_LOC\} \{([A-Z0-9]+)\}$/\1 \2/p' "$mine" | sort -n)
[ "$(echo "$want" | wc -l)" -eq 16 ] || { echo "FAIL: the table in $doc does not have 16 inputs"; exit 1; }
[ "$want" = "$got" ] || { echo "FAIL: the pins in $mine are not those of $doc"; exit 1; }
others=$(grep -v 'p:input_a' gateware/fast/constraints/fast_memory.fdc | sed -nE 's/.*\{PAP_IO_LOC\} \{([A-Z0-9]+)\}.*/\1/p')
twice=$({ echo "$others"; echo "$got" | cut -d' ' -f2; } | sort | uniq -d)
[ -n "$others" ] && [ -z "$twice" ] || { echo "FAIL: used twice: $twice"; exit 1; }
list=$(sed -n '/^## DLA-16 Plus/,/^### The inputs/p; /^### The memory (DDR3)/,/^## DLA-32 Plus/p' "$doc")
for pin in $others; do
    grep -qE "\| $pin \|" <<< "$list" || { echo "FAIL: $pin is not in the DLA-16 Plus's list"; exit 1; }
done
echo "PASS: 16 inputs on the pins of $doc, beside $(echo "$others" | wc -l | tr -d ' ') other pins"
[ "${1:-}" = pins ] && exit 0

# mode (rtl/fast_modes.v) and ns a sample: 16 lanes, 8, 4, 2 and 1; not the one with 32
export CHANGES_MODEL=dla16
runs=
for top in "0 4" "1 8" "3 2" "4 0" "5 0"; do
    for signal in walk noise trigger_noise stream; do runs="$runs;needed1024_$signal $top"; done
done
runs="$runs;needed1024_walk 1 25;needed1024_trigger_walk 0 4;needed1024_walk+7 3 2;needed512_stall 0 4"
# twice those rates, which only the wide path into the memory carries; the memory of 2 MB filled takes 20 minutes
runs="$runs;needed1024_noise 0 2;needed1024_noise 1 4;needed1024_noise 6 0;full1024_noise 1 4"
CHANGES_RUNS=${CHANGES_RUNS:-${runs#;}} bash gateware/fast/sim/check_changes.sh
