#!/bin/bash
# SPDX-License-Identifier: Apache-2.0
#
# Runs the test build with blocks of changes (README.md, "The test build with blocks of changes";
# issue #250, never to be released) in a simulator: sim/fast_tb.v with CHANGES = 1, which reads every
# block and checks every sample as it does the release's. For each run
#   - the blocks the packer made are compared bit for bit with the protocol crate's reference
#     (`packed::ChangesEncoder`), told the same words at the same clocks (sim/changes_spy.v,
#     `changes_check`);
#   - with the test pattern, the blocks as they came over the link go through the host's decoder
#     (`stream_check changes`).
# Then the report is compared with the crate's, and copies of the sources with one thing wrong must be
# found. Needs cargo and Icarus Verilog on the path. Run from the repository's root:
#
#   bash gateware/fast/sim/check_changes.sh             both; with "runs" or "faults" only those
#
# CHANGES_RUNS="noise 2 20;stall 2 20" runs only those, CHANGES_JOBS how many at a time (4). What it
# writes goes under target/fast-changes, which git does not keep. check_release.sh is the release's
# check and does not know of this build.
set -e
what=${1:-both}
work=target/fast-changes
rm -rf "$work"
mkdir -p "$work"
rtl=gateware/fast/rtl
files=(gateware/fast/sim/fast_tb.v gateware/fast/sim/fast_models.v gateware/fast/sim/changes_spy.v
       $rtl/fast_design.v $rtl/fast_clocks.v $rtl/fast_inputs.v $rtl/fast_lanes.v $rtl/fast_divide.v
       $rtl/fast_modes.v $rtl/fast_trigger.v $rtl/trigger_gate.v $rtl/fast_changes_report.v $rtl/fast_settings.v
       $rtl/fast_outputs.v $rtl/fast_light.v $rtl/block_fifo.v $rtl/block_pass.v
       gateware/stream/rtl/stream_core.v gateware/stream/rtl/sample_clock.v gateware/stream/rtl/sample_window.v
       gateware/send/rtl/hspi_sender.v gateware/hear/rtl/hspi_receiver.v gateware/packer/rtl/packed_encoder.v
       gateware/packer/rtl/changes_packer.v
       gateware/fast/sim/memory_stand_in.v gateware/memory/rtl/ddr3_fifo.v gateware/memory/sim/ddr3_model.v)
cargo build -q -j 4 -p logica-fnirsi-dla-protocol --example changes_check --example stream_check \
    --example design_report
tools=$PWD/target/debug/examples
"$tools/design_report" verilog changes | cmp - $rtl/fast_changes_report.v \
    || { echo "FAIL: rtl/fast_changes_report.v is not what design_report verilog changes writes"; exit 1; }

channels=(8 16 32 4 2 1)    # of a mode
times=(1 1 1 1 2 4)         # sample times in a sample
in_word=(4 2 1 8 16 32)     # sample times in a word
# The signals are check_release.sh's: walk, noise, stall, stream and period<n>, `+<hex>` for the lanes
# in use, trigger_ for captures that wait for the trigger.
run() { # signal, mode (rtl/fast_modes.v), nanoseconds a sample takes, the name of the run
    local folder="$work/$4" pattern=0 period=0 noise=0 recover=0 trigger=0 signal=$1 used=0 how said hex from
    case "$signal" in *+*) used=${signal#*+}; signal=${signal%+*} ;; esac
    case "$signal" in trigger_*) trigger=1; signal=${signal#trigger_} ;; esac
    case "$signal" in
        walk) ;;
        noise) noise=1 ;;
        stall) noise=1; recover=1 ;;
        stream) pattern=1 ;;
        period*) pattern=1; period=${signal#period} ;;
        *) echo "FAIL: no signal is called $1"; return ;;
    esac
    mkdir -p "$folder"
    iverilog -g2005 -s fast_tb -P fast_tb.PATTERN=$pattern -P fast_tb.PERIOD="$period" -P fast_tb.NOISE=$noise \
        -P fast_tb.RECOVER=$recover -P fast_tb.MODE="$2" -P fast_tb.DIV="$3" \
        -P fast_tb.MEMORY=1 -P fast_tb.MODES=1 -P fast_tb.PACKED=1 -P fast_tb.RELEASE=1 -P fast_tb.CHANGES=1 \
        -P fast_tb.TAKES=7 -P fast_tb.TRIGGER=$trigger -P fast_tb.LANES_USED="32'h$used" \
        -o "$folder/tb.vvp" "${files[@]}" || { echo "FAIL: it does not compile"; return; }
    (cd "$folder" && vvp -n tb.vvp) | grep -E "^(part|the |PASS|FAIL)" || echo "FAIL: it said neither PASS nor FAIL"
    said=$("$tools/changes_check" "${channels[$2]}" 12 "$folder/went.hex" "$folder/came.hex" || true)
    echo "the reference: $said"
    if [ $pattern = 1 ]; then
        how=${times[$2]}
        [ "$period" = 0 ] || how="period $period"
        for hex in "$folder"/blocks.hex*; do
            from=""
            case "$hex" in *.hex.*) from="from $((${hex##*.} - 250 * in_word[$2]))" ;; esac
            # shellcheck disable=SC2086 # words of the command
            said=$("$tools/stream_check" changes "$hex" $how $from 2> "$folder/said" || true)
            echo "the host's decoder, ${hex##*/}: $said ($(cat "$folder/said"))"
            [ -z "$from" ] || case "$said" in
                *", 0 dropped by the design and said so, from sample 0, the trigger at $((250 * in_word[$2] / times[$2]))"*) ;;
                *) echo "FAIL: the capture is not the one around the trigger" ;;
            esac
        done
    fi
    rm -rf "$folder"
}

# every mode at the stock's top rate, and rates below; the trigger at every place in a word
runs=()
for top in "2 20" "1 8" "0 4" "3 2" "4 0" "5 0"; do
    for signal in walk noise stall stream trigger_stream trigger_noise; do runs+=("$signal $top"); done
done
for top in "2 20" "1 8" "0 4" "3 2"; do runs+=("period1 $top" "period16 $top" "trigger_period16 $top"); done
runs+=("noise 2 25" "stream 2 1000" "stream 1 25" "stream 0 25" "stream 3 5" "noise 3 4" "trigger_walk 2 20"
       "trigger_walk 0 4" "trigger_stream 3 3" "trigger_stream 2 250" "walk+7 3 2" "walk+1f 0 4" "noise+7f 0 4"
       "trigger_noise+7 3 2")
[ -n "${CHANGES_RUNS:-}" ] && IFS=';' read -r -a runs <<< "$CHANGES_RUNS"
jobs=${CHANGES_JOBS:-4}
if [ "$what" != faults ]; then
    for ((first = 0; first < ${#runs[@]}; first += jobs)); do
        some=("${runs[@]:first:jobs}")
        for one in "${some[@]}"; do
            name=${one// /_}
            # shellcheck disable=SC2086 # the run's words are its arguments
            run $one "$name" > "$work/$name.log" 2>&1 &
        done
        wait
        for one in "${some[@]}"; do
            said=$(cat "$work/${one// /_}.log")
            echo "with changes, $one ns:"
            echo "$said" | sed 's/^/    /'
            case "$said" in *FAIL*) exit 1 ;; *PASS*"the reference: PASS"*) ;; *) exit 1 ;; esac
        done
    done
    echo "PASS: all ${#runs[@]} runs"
fi
[ "$what" = runs ] && exit 0

# a fault: what it is, the file, the text it replaces and with what, the run, and the words the
# check must find it with
fault() {
    local good=("${files[@]}") copy text changed said at
    copy="$work/fault_$(basename "$2")"
    text=$(cat "$2")
    changed=${text//"$3"/"$4"}
    [ "$changed" != "$text" ] || { echo "FAIL: the fault \"$1\" is not in $2 any more"; exit 1; }
    printf '%s\n' "$changed" > "$copy"
    for at in "${!files[@]}"; do [ "${files[$at]}" = "$2" ] && files[$at]=$copy; done
    # shellcheck disable=SC2086
    said=$(run $5 fault)
    files=("${good[@]}")
    echo "with a fault, $1: $(echo "$said" | grep FAIL | head -1)"
    case "$said" in *FAIL*"$6"*) ;; *) echo "FAIL: the check did not find it"; exit 1 ;; esac
}
packer=gateware/packer/rtl/changes_packer.v
fault "a report that does not say it sends changes" $rtl/fast_changes_report.v $'32\'h00000001,\n        32\'h000f0001' \
    $'32\'h00000000,\n        32\'h000f0001' "walk 2 20" "that blocks of changes come"
fault "a block that does not begin with the trigger" $rtl/fast_design.v ".in_cut(gate_cut)" ".in_cut(1'b0)" \
    "trigger_stream 0 4" "the trigger's flag is not on the block after the first"
fault "a fold that the packer is not told" $rtl/fast_design.v ".fold(fold)" ".fold(2'd0)" "stream 4 0" \
    "samples at another distance"
fault "the fold of 1 channel as that of 2" $rtl/fast_design.v "3'd5 ? 2'd2" "3'd5 ? 2'd1" "stream 5 0" \
    "samples at another distance"
fault "a drop the block does not say" $packer "drop_owed <= 1'b1" "drop_owed <= 1'b0" "noise 2 20" \
    "a block does not begin where the one before ended"
fault "a change that is one group off" $packer "{1'b1, s3_only}" "{1'b1, s3_only ^ 3'd1}" "walk 2 20" \
    "a channel is not the input the map names for it"
fault "a block that never goes out by time" $packer "flush_due = age[FLUSH_BITS]" "flush_due = 1'b0" "stream 0 25" \
    "the reference has"
echo "PASS: every fault is found"
