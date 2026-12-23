#!/bin/bash
# SPDX-License-Identifier: Apache-2.0
#
# Runs the first release's build (README.md, "The release build": the packer, the memory, the
# modes, the release's report) in a simulator, sim/fast_tb.v with RELEASE = 1: every stock stream
# mode at its top rate and rates below it, and the report field by field; then that the check
# finds a fault, in copies of the sources with one thing wrong. Needs only Icarus Verilog
# (iverilog, vvp) on the path. check.sh runs it, and hands the pattern's blocks to the reference
# decoder besides. Run from the repository's root:
#
#   bash gateware/fast/sim/check_release.sh             both; with "runs" or "faults" only those
#
# RELEASE_RUNS="noise 2 20;stall 2 20" runs only those, RELEASE_JOBS how many at a time (4). What
# it writes goes under target/fast-sim, which git does not keep: release_<signal>_<mode>_<ns>.hex.
set -e
what=${1:-both}
work=target/fast-sim
mkdir -p "$work"
rtl=gateware/fast/rtl
files=(gateware/fast/sim/fast_tb.v gateware/fast/sim/fast_models.v
       $rtl/fast_design.v $rtl/fast_clocks.v $rtl/fast_inputs.v $rtl/fast_lanes.v $rtl/fast_divide.v
       $rtl/fast_modes.v $rtl/fast_report.v $rtl/fast_release_report.v $rtl/fast_settings.v $rtl/word_fifo.v $rtl/plain_blocks.v
       $rtl/block_fifo.v $rtl/block_pass.v
       gateware/stream/rtl/stream_core.v gateware/stream/rtl/sample_clock.v gateware/stream/rtl/sample_window.v
       gateware/send/rtl/hspi_sender.v gateware/hear/rtl/hspi_receiver.v gateware/packer/rtl/packed_encoder.v
       gateware/packer/rtl/word_packer.v
       gateware/fast/sim/memory_stand_in.v gateware/memory/rtl/ddr3_fifo.v gateware/memory/sim/ddr3_model.v)

# The signals (fast_tb.v): on the inputs
#   walk     a walking one: packs; every channel through the lane map
#   noise    random every nanosecond: does not pack. The link stalls, then takes too little: the
#            memory fills, and every sample dropped must be said
#   stall    noise, and the link takes nothing for 24 blocks' time, less than the memory holds:
#            nothing may be dropped, and the memory runs empty again
# and the test pattern
#   stream   the stream pattern: packs in part
#   period<n> a change every n samples; 1 does not pack
run() { # signal, mode (rtl/fast_modes.v), nanoseconds a sample takes, the name of the run[, the settings frames taken]
    local folder="$work/$4" pattern=0 period=0 noise=0 recover=0
    case "$1" in
        walk) ;;
        noise) noise=1 ;;
        stall) noise=1; recover=1 ;;
        stream) pattern=1 ;;
        period*) pattern=1; period=${1#period} ;;
        *) echo "FAIL: no signal is called $1"; return ;;
    esac
    mkdir -p "$folder"
    iverilog -g2005 -s fast_tb -P fast_tb.PATTERN=$pattern -P fast_tb.PERIOD="$period" -P fast_tb.NOISE=$noise \
        -P fast_tb.RECOVER=$recover -P fast_tb.MODE="$2" -P fast_tb.DIV="$3" \
        -P fast_tb.MEMORY=1 -P fast_tb.MODES=1 -P fast_tb.PACKED=1 -P fast_tb.RELEASE=1 -P fast_tb.TAKES="${5:-0}" \
        -o "$folder/tb.vvp" "${files[@]}" || { echo "FAIL: it does not compile"; return; }
    (cd "$folder" && vvp -n tb.vvp "+blocks=../$4.hex") | grep -E "^(part|the |PASS|FAIL)" \
        || echo "FAIL: it said neither PASS nor FAIL"
}

# the stock's top of every channel count: 32 at 50 MS/s, 16 at 125, 8 at 250, 4 at 500, 2 and 1 at
# 1 GS/s; then rates of the stock's table below them, 40 and 4 MS/s among them
runs=()
for top in "2 20" "1 8" "0 4" "3 2" "4 0" "5 0"; do
    for signal in walk noise stall stream; do runs+=("$signal $top"); done
done
for top in "2 20" "1 8" "0 4" "3 2"; do runs+=("period1 $top" "period16 $top"); done
runs+=("noise 2 25" "noise 2 250" "stream 2 1000" "noise 1 10" "noise 1 25" "noise 0 5" "noise 0 25"
       "noise 3 4" "noise 3 5" "noise 3 25" "noise 3 250" "stream 3 1000")
[ -n "${RELEASE_RUNS:-}" ] && IFS=';' read -r -a runs <<< "$RELEASE_RUNS"
if [ "$what" != faults ]; then
    jobs=${RELEASE_JOBS:-4}
    for ((first = 0; first < ${#runs[@]}; first += jobs)); do
        some=("${runs[@]:first:jobs}")
        for one in "${some[@]}"; do
            name="release_${one// /_}"
            run $one "$name" > "$work/$name.log" 2>&1 &
        done
        wait
        for one in "${some[@]}"; do
            said=$(cat "$work/release_${one// /_}.log")
            echo "the release, $one ns:"
            echo "$said" | sed 's/^/    /'
            case "$said" in *FAIL*) exit 1 ;; *PASS*) ;; *) exit 1 ;; esac
        done
    done
fi
# with every part that takes settings (the builds have none yet): the nonces come back through the
# whole design
if [ "$what" != faults ]; then
    said=$(run walk 2 20 release_settings 7)
    echo "the release, the settings frames taken: $(echo "$said" | grep -E '^(PASS|FAIL)')"
    case "$said" in *FAIL*) exit 1 ;; *PASS*) ;; *) exit 1 ;; esac
fi
[ "$what" = runs ] && exit 0

# a fault: what it is, the file, the text it replaces and with what, the run, and the words the
# check must find it with
fault() {
    local good=("${files[@]}") copy text changed said at
    copy="$work/release_fault_$(basename "$2")"
    text=$(cat "$2")
    changed=${text//"$3"/"$4"}
    [ "$changed" != "$text" ] || { echo "FAIL: the fault \"$1\" is not in $2 any more"; exit 1; }
    printf '%s\n' "$changed" > "$copy"
    for at in "${!files[@]}"; do [ "${files[$at]}" = "$2" ] && files[$at]=$copy; done
    said=$(run $5 release_fault)
    files=("${good[@]}")
    echo "with a fault, $1: $(echo "$said" | grep -E '^(PASS|FAIL)')"
    case "$said" in *FAIL*"$6"*) ;; *) echo "FAIL: the check did not find it"; exit 1 ;; esac
}
fault "32 channels offered at 62.5 MS/s" $rtl/fast_release_report.v "32'h00140020" "32'h00100020" "stream 2 20" \
    "a width's top in the release report is not the stock's"
fault "a rate of the stock's left out" $rtl/fast_release_report.v "32'h00007fff" "32'h00007f7f" "stream 2 20" \
    "the release report's rates are not the stock's"
fault "a report with a wrong checksum" $rtl/fast_release_report.v "32'h35b46aa1" "32'h35b46aa0" "walk 2 20" \
    "the release report's checksum is wrong"
fault "the status a word early" gateware/stream/rtl/stream_core.v "report_last - 6'd1" "report_last - 6'd0" "walk 2 20" \
    "a word with a line not driven"
fault "a report without its status" gateware/stream/rtl/stream_core.v "report_last} + 10'd6" "report_last}" "walk 2 20" \
    "the release report and its status are not as long as they say"
fault "a sample of 32 channels every 21 ns" $rtl/fast_divide.v "divide - 24'd8" "divide - 24'd7" "period1 2 20" \
    "the blocks did not come at the mode's rate"
fault "a sample every 21 ns, in blocks of runs" $rtl/fast_divide.v "divide - 24'd8" "divide - 24'd7" "period16 2 20" \
    "the blocks did not come at the mode's rate"
fault "two of the 32 inputs swapped" $rtl/fast_modes.v "all <= samples[31:0]" \
    "all <= {samples[30], samples[31], samples[29:0]}" "walk 2 20" "a channel is not the input the map names for it"
fault "a bit of the 32 channels lost" $rtl/fast_modes.v "all <= samples[31:0]" "all <= samples[31:0] & ~32'd4" \
    "stream 2 20" "a sample is not the test pattern's"
fault "a drop the block does not say" gateware/packer/rtl/word_packer.v "m_trigger[e1_slot], m_dropped[e1_slot]" "m_trigger[e1_slot], 1'b0" \
    "noise 2 20" "a block does not begin where the one before ended"
fault "a full memory that is written on" gateware/memory/rtl/ddr3_fifo.v "wire stored_full = free == 0" \
    "wire stored_full = 1'b0" "noise 2 20" ""
