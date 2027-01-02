#!/bin/bash
# SPDX-License-Identifier: Apache-2.0
#
# Runs the fast design in a simulator (sim/fast_tb.v), without and with the memory
# (sim/memory_stand_in.v), and hands the blocks of the test pattern to the reference decoder,
# which checks every sample, and the builds' report to the protocol crate's reader (README.md).
# First the modes on their own (sim/check_modes.sh), the settings frames (sim/check_settings.sh) and the first release's build
# (sim/check_release.sh), whose blocks the reference decoder reads too. Needs cargo and
# Icarus Verilog (iverilog, vvp) on the path. Run from the repository's root:
#
#   bash gateware/fast/sim/check.sh
#
# What it writes goes under target/fast-sim, which git does not keep.
set -e
work=target/fast-sim
mkdir -p "$work"
# the report in the sources is the protocol crate's
cargo run -q -p logica-fnirsi-dla-protocol --example design_report -- verilog \
    | diff -q - gateware/fast/rtl/fast_report.v >/dev/null \
    || { echo "FAIL: rtl/fast_report.v is not what design_report verilog writes"; exit 1; }
cargo run -q -p logica-fnirsi-dla-protocol --example design_report -- verilog release \
    | diff -q - gateware/fast/rtl/fast_release_report.v >/dev/null \
    || { echo "FAIL: rtl/fast_release_report.v is not what design_report verilog release writes"; exit 1; }
# the builds with blocks of changes, their reports too, and that a fault in them is found (an hour;
# README.md, "Blocks of changes" and "Changes when needed")
bash gateware/fast/sim/check_changes.sh
# the trigger on its own, against the protocol crate's reference, and that a fault in
# it is found (about two minutes)
bash gateware/fast/sim/check_trigger.sh
# the gate that holds the words back until it fires, and that a fault in it is found
bash gateware/fast/sim/check_gate.sh
# the signal outputs on their own, behind the settings frames, and that a fault in them is found (about three minutes)
bash gateware/fast/sim/check_outputs.sh
# the status light on its own, and that a fault in it is found
bash gateware/fast/sim/check_light.sh
# the input pins low once after the start (rtl/input_release.v)
bash gateware/fast/sim/check_pin_release.sh
# the modes and their divider on their own, and that a fault in them is found
bash gateware/fast/sim/check_modes.sh
# the settings frames on their own, and that a fault in them is found; then the frames to the
# protocol crate's readers, which must take the same ones
bash gateware/fast/sim/check_settings.sh
for takes in 7 0; do
    said=$(cargo run -q -p logica-fnirsi-dla-protocol --example settings_check -- "$work/settings_$takes.log" $takes)
    echo "settings_$takes.log: $said"
    case "$said" in PASS*) ;; *) exit 1 ;; esac
done
# the first release's build, its report, and that a fault in them is found; then its blocks of the
# pattern to the reference decoder (modes 4 and 5 are folded: 2 and 4 sample times in a sample)
rm -f "$work"/release_*.hex "$work"/release_trigger_*.hex.*
bash gateware/fast/sim/check_release.sh
for hex in "$work"/release_stream_*.hex "$work"/release_period*.hex; do
    case "$hex" in
        */release_period*) how=${hex##*/release_period}; how="period ${how%%_*}" ;;
        */release_stream_4_*) how=2 ;;
        */release_stream_5_*) how=4 ;;
        *) how=1 ;;
    esac
    said=$(cargo run -q -p logica-fnirsi-dla-protocol --example stream_check -- "$hex" $how)
    echo "$(basename "$hex"): $said"
    case "$said" in PASS*) ;; *) exit 1 ;; esac
done
# the captures that waited for the trigger: block 0 the 250 words before the sample it fired on,
# which ends the file's name, and that sample the first of a block that says so
words=(4 2 1 8 16 32)       # the samples in a word, a mode
samples=(4 2 1 8 8 8)       # and the block's samples
for hex in "$work"/release_trigger_stream_*.hex.* "$work"/release_trigger_period*.hex.*; do
    IFS=_ read -r _ _ signal mode _ <<< "${hex##*/}"
    case "$signal" in
        period*) how="period ${signal#period}" ;;
        *) how=$((words[mode] / samples[mode])) ;;
    esac
    said=$(cargo run -q -p logica-fnirsi-dla-protocol --example stream_check -- "$hex" $how from $((${hex##*.} - 250 * words[mode])))
    echo "$(basename "$hex"): $said"
    case "$said" in "PASS: "*", 0 dropped by the design and said so, from sample 0, the trigger at $((250 * samples[mode]))"*) ;;
        *) echo "FAIL: the capture is not the one around the trigger"; exit 1 ;;
    esac
done
files=(gateware/fast/sim/fast_tb.v gateware/fast/sim/fast_models.v
       gateware/fast/rtl/fast_design.v gateware/fast/rtl/fast_clocks.v gateware/fast/rtl/fast_inputs.v
       gateware/fast/rtl/fast_lanes.v gateware/fast/rtl/fast_divide.v gateware/fast/rtl/fast_modes.v gateware/fast/rtl/fast_trigger.v gateware/fast/rtl/trigger_gate.v gateware/fast/rtl/fast_report.v gateware/fast/rtl/fast_release_report.v gateware/fast/rtl/fast_settings.v gateware/fast/rtl/fast_outputs.v gateware/fast/rtl/fast_light.v gateware/fast/rtl/word_fifo.v gateware/fast/rtl/plain_blocks.v
       gateware/stream/rtl/stream_core.v gateware/stream/rtl/sample_clock.v gateware/stream/rtl/sample_window.v
       gateware/send/rtl/hspi_sender.v gateware/hear/rtl/hspi_receiver.v gateware/packer/rtl/packed_encoder.v
       gateware/packer/rtl/word_packer.v gateware/fast/rtl/block_fifo.v gateware/fast/rtl/block_pass.v)
memory_files=(gateware/fast/sim/memory_stand_in.v gateware/memory/rtl/ddr3_fifo.v gateware/memory/sim/ddr3_model.v)
# the test pattern and the inputs, each without and with the memory (the builds' one mode, 8
# lanes at 250 MS/s), then with the memory every mode the start may ask for (rtl/fast_modes.v):
# pattern, memory, modes from the start, mode, and the nanoseconds a sample takes (0: the mode's
# own); then each width at lower rates of 1 GS/s divided by a whole number (rtl/fast_divide.v):
# 1-2-5 steps down to 1 MS/s, divides under 8 that keep 1 to 3 samples a clock, and 32 lanes at
# 100 MS/s, more than the core takes; 40 and 4 MS/s (25 and 250 ns), the stock analyser's rates
# that are no 1-2-5 step. The builds with the memory pack (PACKED = 1,
# gateware/packer/rtl/word_packer.v): every run with the modes is packed, and a sixth field is
# the test pattern's period (the start's word 9; 0 the stream pattern, 1 a change at every
# sample, more a pattern that packs), for the doubled modes of #208 at a word a clock.
runs=("1 0 0 0 0" "0 0 0 0 0" "1 1 1 0 0" "0 1 1 0 0")
[ "${FAST_MODES:-all}" != old ] && for mode in 1 2 3 4 5 6 7; do runs+=("1 1 1 $mode 0" "0 1 1 $mode 0"); done
[ "${FAST_MODES:-all}" != old ] && runs+=(
    "1 1 1 0 5" "0 1 1 0 5" "1 1 1 0 6" "1 1 1 0 10" "1 1 1 0 1000" "0 1 1 0 1000"
    "1 1 1 1 9" "1 1 1 1 10" "0 1 1 1 10" "1 1 1 1 1000"
    "1 1 1 2 20" "0 1 1 2 20" "1 1 1 2 1000" "0 1 1 2 1000" "1 1 1 2 10"
    "1 1 1 3 3" "0 1 1 3 3" "1 1 1 3 4" "1 1 1 3 5" "0 1 1 3 5" "1 1 1 3 7" "1 1 1 3 100" "1 1 1 3 1000"
    "1 1 1 0 25" "0 1 1 0 25" "1 1 1 0 250" "1 1 1 2 25" "1 1 1 2 250" "0 1 1 2 250")
# the doubled modes at a word a clock (4 lanes at 1 GS/s, 8 at 500 MS/s, 16 at 250, 32 at 125 and
# 100), each with a pattern that changes at every sample (the worst case), one like a busy bus
# (a change every 16 samples at the top rate: 62.5 million a second at 4 lanes, half of K at 32)
# and one that stands still for 100,000 samples at a time
[ "${FAST_MODES:-all}" != old ] && for target in "3 1" "0 2" "1 4" "2 8" "2 10"; do
    for period in 1 16 100000; do runs+=("1 1 1 $target $period"); done
    runs+=("0 1 1 $target")
done
[ -n "${FAST_RUNS:-}" ] && IFS=';' read -r -a runs <<< "$FAST_RUNS"
names=("8 channels at 250 MS/s" "16 channels at 125 MS/s" "32 channels at 62.5 MS/s" "4 channels at 500 MS/s"
       "2 channels at 1 GS/s, folded" "1 channel at 1 GS/s, folded" "4 channels at 1 GS/s" "32 channels at 125 MS/s")
times=(1 1 1 1 2 4 1 1)
channels=(8 16 32 4 2 1 4 32)
for run in "${runs[@]}"; do
    set -- $run
    pattern=$1
    memory=$2
    modes=$3
    mode=$4
    div=${5:-0}
    period=${6:-0}
    packed=$modes
    extra=()
    [ "$memory" = 1 ] && extra=("${memory_files[@]}")
    iverilog -g2005 -P fast_tb.PATTERN=$pattern -P fast_tb.MEMORY=$memory -P fast_tb.MODES=$modes \
        -P fast_tb.MODE=$mode -P fast_tb.DIV=$div -P fast_tb.PACKED=$packed -P fast_tb.PERIOD=$period \
        -o "$work/tb.vvp" "${files[@]}" "${extra[@]}"
    hex=blocks$pattern$memory$modes${mode}_${div}_$period.hex
    output=$(cd "$work" && vvp -n tb.vvp +blocks=$hex)
    echo "$output" | grep -E "^(part|the memory|reports|PASS|FAIL)" || true
    result=$(echo "$output" | grep -E "^(PASS|FAIL)" || true)
    what="the inputs, through the lane map"
    [ "$pattern" = 1 ] && what="the test pattern"
    [ "$memory" = 1 ] && what="$what, with the memory"
    [ "$modes" = 1 ] && what="$what, mode $mode from the start (${names[$mode]})"
    [ "$div" != 0 ] && what="$what, at $div ns a sample"
    [ "$packed" = 1 ] && what="$what, packed"
    [ "$period" != 0 ] && what="$what, the pattern changing every $period samples"
    echo "$what: ${result:-FAIL: it said neither PASS nor FAIL}"
    case "$result" in PASS*) ;; *) exit 1 ;; esac
    if [ "$modes" = 1 ]; then
        # the report, read by the protocol crate's reader, the driver's: while the memory
        # calibrated, and after
        for calibrated in 0 1; do
            cargo run -q -p logica-fnirsi-dla-protocol --example design_report -- \
                check "$work/report_$calibrated.hex" "$pattern" "$calibrated" || exit 1
        done
    fi
    if [ "$pattern" = 1 ]; then
        # the reference decoder: every sample, and the drops the design said
        if [ "$period" != 0 ]; then
            said=$(cargo run -q -p logica-fnirsi-dla-protocol --example stream_check -- "$work/$hex" period "$period")
        else
            said=$(cargo run -q -p logica-fnirsi-dla-protocol --example stream_check -- "$work/$hex" "${times[$mode]}")
        fi
        echo "$said"
        dropped=$(echo "$result" | sed -E 's/.*said ([0-9]+) samples dropped.*/\1/')
        suffix=", ${channels[$mode]} channels"
        if [ "${channels[$mode]}" = 32 ]; then suffix=""; fi
        case "$said" in PASS*", $dropped dropped by the design and said so$suffix") ;;
            *) echo "FAIL: the decoder does not find the $dropped dropped samples the blocks say"; exit 1 ;;
        esac
    fi
done
