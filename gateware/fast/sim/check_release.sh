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
       $rtl/fast_modes.v $rtl/fast_trigger.v $rtl/trigger_gate.v $rtl/fast_report.v $rtl/fast_release_report.v $rtl/fast_settings.v $rtl/fast_outputs.v $rtl/fast_light.v $rtl/word_fifo.v $rtl/plain_blocks.v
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
# <signal>+<hex> names the lanes in use in the start's word 10, a bit a lane: walk+7 has the walking
# one on their inputs and the others low, spare+7 has noise on the others, and its blocks must be
# walk+7's to the byte.
# trigger_<signal> instead makes captures that wait for the trigger (TRIGGER = 1 in fast_tb.v), one
# for every place the trigger's sample can have in a word; each writes its own blocks:
# release_trigger_<signal>_<mode>_<ns>.hex.<the pattern's sample it fired on>
run() { # signal, mode (rtl/fast_modes.v), nanoseconds a sample takes, the name of the run
    local folder="$work/$4" pattern=0 period=0 noise=0 recover=0 trigger=0 signal=$1 used=0 spare=0
    case "$signal" in *+*) used=${signal#*+}; signal=${signal%+*} ;; esac
    case "$signal" in trigger_*) trigger=1; signal=${signal#trigger_} ;; esac
    case "$signal" in
        walk) ;;
        spare) spare=1 ;;
        noise) noise=1 ;;
        stall) noise=1; recover=1 ;;
        stream) pattern=1 ;;
        period*) pattern=1; period=${signal#period} ;;
        *) echo "FAIL: no signal is called $1"; return ;;
    esac
    mkdir -p "$folder"
    iverilog -g2005 -s fast_tb -P fast_tb.PATTERN=$pattern -P fast_tb.PERIOD="$period" -P fast_tb.NOISE=$noise \
        -P fast_tb.RECOVER=$recover -P fast_tb.MODE="$2" -P fast_tb.DIV="$3" \
        -P fast_tb.MEMORY=1 -P fast_tb.MODES=1 -P fast_tb.PACKED=1 -P fast_tb.RELEASE=1 -P fast_tb.TAKES=7 \
        -P fast_tb.TRIGGER=$trigger -P fast_tb.LANES_USED="32'h$used" -P fast_tb.SPARE=$spare \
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
# the trigger in every mode at its top, on the pattern and on the inputs, and at rates below
for top in "2 20" "1 8" "0 4" "3 2" "4 0" "5 0"; do
    for signal in stream noise; do runs+=("trigger_$signal $top"); done
done
for top in "2 20" "1 8" "0 4" "3 2"; do runs+=("trigger_period1 $top" "trigger_period16 $top"); done
runs+=("trigger_walk 2 20" "trigger_walk 0 4" "trigger_stream 0 5" "trigger_stream 3 3" "trigger_period16 1 25"
       "trigger_stream 2 250")
# lanes that are not in use: 3 channels on 4 lanes, 5 on 8, 9 on 16, 17 on 32, and 1 on a fold of 2
for lanes in "7 3 2" "1f 0 4" "1ff 1 8" "1ffff 2 20" "1 4 0"; do
    runs+=("walk+$lanes" "spare+$lanes")
done
runs+=("noise+7f 0 4" "stream+3ff 1 8" "trigger_noise+fffffff7 2 20" "trigger_noise+7 3 2")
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
# a busy input on a spare lane costs nothing
for one in "${runs[@]}"; do
    case "$one" in spare+*) ;; *) continue ;; esac
    name=${one// /_}
    quiet="$work/release_walk${name#spare}.hex"
    [ -f "$quiet" ] || continue
    cmp "$work/release_$name.hex" "$quiet" || { echo "FAIL: the inputs on spare lanes change the blocks of $one"; exit 1; }
    echo "the release, $one ns: the blocks are the same as with quiet inputs on the spare lanes"
done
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
fault "a trigger of 15 levels" $rtl/fast_release_report.v "32'h0003ff10" "32'h0003ff0f" "walk 2 20" \
    "the release report does not say its trigger"
fault "outputs in units of 10 ns" $rtl/fast_release_report.v "32'h00001388" "32'h00002710" "walk 2 20" \
    "the release report does not say its four outputs"
fault "a report for the other model" $rtl/fast_release_report.v $'32\'h000000fa,\n        32\'h00100001' \
    $'32\'h000000fc,\n        32\'h00100001' "walk 2 20" \
    "the release report does not name the model it was built for"
fault "a report with a wrong checksum" $rtl/fast_release_report.v "32'h70d03e28" "32'h70d03e29" "walk 2 20" \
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
fault "a start that does not wait" gateware/stream/rtl/stream_core.v "got[KEEP_BITS == 4 ? 11 : 0][0]" "1'b0" \
    "trigger_stream 0 4" ""
fault "a start of 12 words that is taken for a shorter one" gateware/stream/rtl/stream_core.v "rx_words >= 11'd12" "rx_words >= 11'd13" \
    "trigger_stream 0 4" ""
fault "a block that does not begin with the trigger" $rtl/fast_design.v ".in_cut(gate_cut)" ".in_cut(1'b0)" \
    "trigger_stream 0 4" "the trigger's flag is not on the block after the first"
fault "a table taken while a capture runs" $rtl/fast_design.v ".table_held(run)" ".table_held(1'b0)" \
    "trigger_stream 0 4" "the status"
fault "the status forgets a stopped trigger" $rtl/fast_design.v "else if (active || restart_met[1])" "else" \
    "trigger_stream 0 4" "the status does not say how far the trigger is"
fault "the status keeps the last capture's trigger" $rtl/fast_design.v "else if (active || restart_met[1])" "else if (1'b0)" \
    "trigger_stream 0 4" "the status does not say how far the trigger is"
fault "a 16 channel trigger as at 8" $rtl/fast_design.v "sample_bits <= 3'd4" "sample_bits <= 3'd3" "trigger_stream 1 8" ""
fault "the trigger too early for the words before it" $rtl/trigger_gate.v "sample_bits)) - KEPT;" "sample_bits)) - KEPT - 13'd868;" \
    "trigger_walk 0 4" ""
fault "the outputs held low" $rtl/fast_design.v ".pwm_out(pwm_out));" ".pwm_out()); assign pwm_out = 4'b0000;" "walk 2 20" \
    "a signal output did not begin"
fault "a start that switches the outputs off" $rtl/fast_design.v ".ready(clk_ready)" ".ready(clk_ready && !restart)" "walk 2 20" \
    "a signal output missed its step"
fault "a capture's end switches the outputs off" $rtl/fast_design.v ".ready(clk_ready)" ".ready(clk_ready && !ending)" "walk 2 20" \
    "a signal output"
fault "an output high from load to the first start" $rtl/fast_design.v ".pwm_out(pwm_out));" ".pwm_out()); assign pwm_out = setting_given ? outputs.pwm_out : 4'b0001;" "walk 2 20" \
    "a signal output that is off is not low"
fault "the light waits on after a stop" $rtl/fast_design.v ".waiting(run && trigger_state[0])" ".waiting(trigger_state[0])" "trigger_stream 0 4" \
    "the light"
fault "the light does not say it waits" $rtl/fast_design.v ".waiting(run && trigger_state[0])" ".waiting(1'b0)" "trigger_stream 0 4" \
    "the light"
fault "the light does not say a drop" $rtl/fast_design.v ".capturing(run), .lost(blk_lost)" ".capturing(run), .lost(1'b0)" "noise 0 4" "the light"
fault "the light does not say it captures" $rtl/fast_design.v ".capturing(run)" ".capturing(1'b0)" "walk 2 20" "the light"
fault "the light does not take the MCU's state" $rtl/fast_design.v ".given(light_given)" ".given(1'b0)" "walk 2 20" "the light"
fault "the core's light" $rtl/fast_design.v "if (TAKES[2]) begin : states" "if (1'b0) begin : states" "walk 2 20" "the light"
fault "a start whose lanes in use are not taken" gateware/stream/rtl/stream_core.v "rx_words >= 11'd11" "1'b0" "spare+7 3 2" \
    "a channel is not the input the map names for it"
fault "a start without lanes in use has none" $rtl/fast_design.v "start_lanes_used == 32'd0 ?" "1'b0 ?" "walk 2 20" \
    "no lane was ever high"
fault "a trigger that does not see an input on a spare lane" $rtl/fast_modes.v "assign kept_samples = samples" \
    "assign kept_samples = samples & {8{used}}" "trigger_noise+fffffff7 2 20" ""
fault "a full memory that is written on" gateware/memory/rtl/ddr3_fifo.v "wire stored_full = free == 0" \
    "wire stored_full = 1'b0" "noise 2 20" ""
