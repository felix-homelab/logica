#!/bin/bash
# SPDX-License-Identifier: Apache-2.0
#
# Runs the builds with blocks of changes (README.md, "Blocks of changes" and "Changes when needed";
# issue #250) in a simulator: sim/fast_tb.v with CHANGES = 1, which reads every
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
# check and does not know of these builds. CHANGES_MODEL=dla16 is for check_dla16.sh.
set -e
what=${1:-both}
model=${CHANGES_MODEL:-dla32}
work=target/fast-changes
[ "$model" = dla16 ] && work=target/fast-dla16
rm -rf "$work"
mkdir -p "$work"
rtl=gateware/fast/rtl
files=(gateware/fast/sim/fast_tb.v gateware/fast/sim/fast_models.v gateware/fast/sim/changes_spy.v
       $rtl/fast_design.v $rtl/fast_clocks.v $rtl/fast_inputs.v $rtl/fast_lanes.v $rtl/fast_divide.v
       $rtl/fast_modes.v $rtl/fast_trigger.v $rtl/trigger_gate.v $rtl/fast_changes_report.v
       $rtl/fast_needed_report.v $rtl/fast_settings.v
       $rtl/fast_outputs.v $rtl/fast_light.v $rtl/block_fifo.v $rtl/block_pass.v
       gateware/stream/rtl/stream_core.v gateware/stream/rtl/sample_clock.v gateware/stream/rtl/sample_window.v
       gateware/send/rtl/hspi_sender.v gateware/hear/rtl/hspi_receiver.v gateware/packer/rtl/packed_encoder.v
       gateware/packer/rtl/changes_packer.v gateware/packer/rtl/changes_blocks.v
       gateware/packer/rtl/wide_packer.v gateware/packer/rtl/wide_sender.v
       gateware/fast/sim/memory_stand_in.v gateware/memory/rtl/ddr3_fifo.v gateware/memory/sim/ddr3_model.v)
cargo build -q -j 4 -p logica-fnirsi-dla-protocol --example changes_check --example stream_check \
    --example design_report
tools=$PWD/target/debug/examples
inputs=32
if [ "$model" = dla16 ]; then
    # the two files of the DLA-16 Plus in the place of the release's (gateware/fast/build_dla16.tcl)
    inputs=16
    for at in "${!files[@]}"; do
        case "${files[$at]}" in
            "$rtl/fast_inputs.v") files[$at]=gateware/fast/dla16/dla16_inputs.v ;;
            "$rtl/fast_needed_report.v") files[$at]=gateware/fast/dla16/dla16_report.v ;;
        esac
    done
    "$tools/design_report" verilog dla16 | cmp - gateware/fast/dla16/dla16_report.v \
        || { echo "FAIL: dla16/dla16_report.v is not what design_report verilog dla16 writes"; exit 1; }
fi
for report in changes needed; do
    "$tools/design_report" verilog $report | cmp - $rtl/fast_${report}_report.v \
        || { echo "FAIL: rtl/fast_${report}_report.v is not what design_report verilog $report writes"; exit 1; }
done

channels=(8 16 32 4 2 1 4 32)   # of a mode
times=(1 1 1 1 2 4 1 1)         # sample times in a sample
in_word=(4 2 1 8 16 32 8 1)     # sample times in a word
# The signals are check_release.sh's: walk, noise, stall, stream and period<n>, `+<hex>` for the lanes
# in use, trigger_ for captures that wait for the trigger; and `recover`, the stream pattern while the link
# stalls and goes on. needed<groups>_ in front is the build with changes when needed, with that
# PLAIN_FROM; set<groups>_ the one built with other levels, whose start names these; switch<groups>_ the one
# whose link turns between keeping up and not all the time (SWITCH of fast_tb.v).
# The builds with changes when needed have the wide path to the memory (README.md, "The wide path"), the
# others the one of 32 bits. full<groups>_ has 2 MB of memory in place of 32 KB, which noise fills while
# the link takes 300 MB/s (FULL); narrow_ in front of it is the same with the path of 32 bits;
# gone<groups>_ is told that the memory never calibrated, heldup<groups>_ has a memory whose reads are held up.
run() { # signal, mode (rtl/fast_modes.v), nanoseconds a sample takes, the name of the run
    local folder="$work/$4" set=0 switch=0 pattern=0 period=0 noise=0 recover=0 trigger=0 signal=$1 used=0 how said hex from plain=1920
    local wide=0 full=0 gone=0 heldup=0 bits=11 define=
    case "$signal" in narrow_*) wide=-1; signal=${signal#narrow_} ;; esac
    case "$signal" in full*) full=1; bits=17; signal=needed${signal#full} ;; gone*) gone=1; signal=needed${signal#gone} ;;
        heldup*) heldup=1; signal=needed${signal#heldup} ;; esac
    case "$signal" in set*) set=1; signal=needed${signal#set} ;; switch*) switch=1; signal=needed${signal#switch} ;; esac
    case "$signal" in needed*) plain=${signal#needed}; plain=${plain%%_*}; signal=${signal#*_}; wide=$((wide + 1)) ;; esac
    case "$signal" in *+*) used=${signal#*+}; signal=${signal%+*} ;; esac
    case "$signal" in trigger_*) trigger=1; signal=${signal#trigger_} ;; esac
    case "$signal" in
        walk) ;;
        noise) noise=1 ;;
        stall) noise=1; recover=1 ;;
        stream) pattern=1 ;;
        recover) pattern=1; recover=1 ;;
        period*) pattern=1; period=${signal#period} ;;
        *) echo "FAIL: no signal is called $1"; return ;;
    esac
    # a doubled rate fills 32 KB within part 1
    case "$2 $3" in "0 2" | "1 4" | "6 0" | "7 0") [ $bits = 17 ] || bits=13 ;; esac
    mkdir -p "$folder"
    # the macro as in the builds (gateware/fast/wide_path.tcl), and not where the path is not built
    [ $wide = 1 ] && define=-DWIDE_PATH
    iverilog -g2005 $define -s fast_tb -P fast_tb.PATTERN=$pattern -P fast_tb.PERIOD="$period" -P fast_tb.NOISE=$noise \
        -P fast_tb.RECOVER=$recover -P fast_tb.MODE="$2" -P fast_tb.DIV="$3" \
        -P fast_tb.MEMORY=1 -P fast_tb.MODES=1 -P fast_tb.PACKED=1 -P fast_tb.RELEASE=1 -P fast_tb.CHANGES=1 \
        -P fast_tb.WIDE=$wide -P fast_tb.FULL=$full -P fast_tb.MEMORY_BITS=$bits -P fast_tb.UNCALIBRATED=$gone -P fast_tb.HELD_UP=$heldup \
        -P fast_tb.PLAIN_FROM="$plain" -P fast_tb.SET_LEVELS=$set -P fast_tb.SWITCH=$switch \
        -P fast_tb.TAKES=7 -P fast_tb.TRIGGER=$trigger -P fast_tb.INPUTS=$inputs -P fast_tb.LANES_USED="32'h$used" \
        -o "$folder/tb.vvp" "${files[@]}" || { echo "FAIL: it does not compile"; return; }
    (cd "$folder" && vvp -n tb.vvp) | grep -E "^(part|the |PASS|FAIL)" || echo "FAIL: it said neither PASS nor FAIL"
    said=$("$tools/changes_check" "${channels[$2]}" 12 "$folder/went.hex" "$folder/came.hex" "$plain" || true)
    echo "the reference: $said"
    if [ $pattern = 1 ]; then
        how=${times[$2]}
        [ "$period" = 0 ] || how="period $period"
        for hex in "$folder"/blocks.hex*; do
            # a switch run writes each capture to a file of its own, and nothing before the first
            [ $switch = 1 ] && [ "$hex" = "$folder/blocks.hex" ] && [ ! -s "$hex" ] && continue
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
# changes when needed, in stretches where the two kinds differ: the stream pattern needs 680 groups in 250
# words on 8 lanes and 280 to 720 on the others, so there the limit is 256
runs+=("needed512_recover 0 4" "needed512_recover 1 8" "needed256_recover 2 20" "needed256_recover 3 2"
       "needed256_recover 4 0" "needed256_recover 5 0" "needed512_stall 0 4" "needed512_noise 0 4"
       "needed512_noise 3 2" "needed512_walk 0 4" "needed512_walk 2 20" "needed128_period16 1 8"
       "needed512_trigger_stream 0 4" "needed256_trigger_stream 3 2" "needed256_trigger_stream 2 20"
       "needed512_trigger_noise 0 4" "needed512_stream 0 25" "needed1024_stall 1 8")
# the levels from the start; and the turns, wherever they fall
runs+=("set512_recover 0 4" "set1024_stall 1 8" "switch512_stream 0 4" "switch256_stream 1 8" "switch256_stream 2 20"
       "switch256_stream 3 2" "switch256_stream 5 0")
# the doubled rates, 512 MB/s of noise; the way past a memory that never calibrated; and noise until 2 MB are
# full (these four take about 20 minutes each)
runs+=("needed1024_noise 0 2" "needed1024_noise 1 4" "needed1024_noise 6 0" "needed1024_noise 7 0"
       "needed1024_trigger_noise 0 2" "needed1024_trigger_noise 7 0" "gone1024_noise 0 4" "gone1024_noise 2 20"
       "heldup1024_noise 0 4" "heldup1024_noise 2 20"
       "full1024_noise 0 2" "full1024_noise 1 4" "full1024_noise 6 0" "full1024_noise 7 0")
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
    # (perl: the Mac's bash takes half a minute to replace a text in a file of this size)
    changed=$(from=$3 to=$4 perl -0pe 's/\Q$ENV{from}\E/$ENV{to}/g' "$2")
    [ "$changed" != "$text" ] || { echo "FAIL: the fault \"$1\" is not in $2 any more"; exit 1; }
    printf '%s\n' "$changed" > "$copy"
    for at in "${!files[@]}"; do [ "${files[$at]}" = "$2" ] && files[$at]=$copy; done
    # shellcheck disable=SC2086
    said=$(run $5 fault)
    files=("${good[@]}")
    echo "with a fault, $1: $(echo "$said" | grep FAIL | head -1)"
    case "$said" in *FAIL*"$6"*) ;; *) echo "FAIL: the check did not find it"; exit 1 ;; esac
}
if [ "$model" = dla16 ]; then
    in=gateware/fast/dla16/dla16_inputs.v
    fault "two inputs swapped" $in ".DI(pins[i])" ".DI(pins[i ^ 1])" "needed1024_walk 0 4" \
        "a channel is not the input the map names for it"
    fault "a pin this model does not have, on input 3" $in ".DI(pins[i])" ".DI(pins[i == 3 ? 19 : i])" \
        "needed1024_walk 1 8" "a channel is not the input the map names for it"
    fault "the DLA-32 Plus's model" gateware/fast/dla16/dla16_report.v "32'h000000fc" "32'h000000fa" \
        "needed1024_walk 0 4" "the model it was built for"
    echo "PASS: every fault is found"
    exit 0
fi
packer=gateware/packer/rtl/changes_packer.v
blocks=gateware/packer/rtl/changes_blocks.v     # the same of the builds with the wide path
fault "a report that does not say it sends changes" $rtl/fast_changes_report.v $'32\'h00000001,\n        32\'h000f0001' \
    $'32\'h00000000,\n        32\'h000f0001' "walk 2 20" "that blocks of changes come"
fault "a report an older Logica takes" $rtl/fast_changes_report.v "32'h00000002, 32'h000e0001" \
    "32'h00000001, 32'h000e0001" "walk 2 20" "interface 2"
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
design=$rtl/fast_design.v
told="the packer is not told whether the link keeps up"
pressed="the design does not say rightly whether the link keeps up"
fault "a link that never counts as keeping up" $design "easy_met[0], !pressed" "easy_met[0], 1'b0" "needed512_recover 0 4" \
    "$told"
fault "a link that always counts as keeping up" $design "easy_met[0], !pressed" "easy_met[0], 1'b1" \
    "needed512_recover 0 4" "$told"
fault "the link's word the wrong way round" $design "easy_met[0], !pressed" "easy_met[0], pressed" \
    "needed512_recover 0 4" "$told"
fault "one level instead of two" $design "~|(held & eased_bits)" "~|(held & pressed_bits)" \
    "needed512_recover 0 4" "$pressed"
fault "a memory that is not calibrated counted as empty" $design "|| !mem_ok || held_much" "|| held_much" \
    "needed512_recover 0 4" "$pressed"
fault "a limit one step too high" $blocks "used[10:7] >= easy_from" "used[10:7] > easy_from" \
    "needed512_stream 0 4" "the reference has"
fault "a block that asks whether the link keeps up at its end" $blocks "block_easy && used" "s3_easy && used" \
    "needed512_recover 0 4" "the reference has"
fault "a start's limit that is not taken" $design "setting[17:14] != 4'd0" "1'b0" "set512_recover 0 4" \
    "the reference has"
fault "a start's upper level that is not taken" $design "setting[22:18] != 5'd0" "1'b0" "set512_recover 0 4" \
    "$pressed"
fault "a start's lower level that is not taken" $design "setting[27:23] != 5'd0" "1'b0" "set512_recover 0 4" \
    "$pressed"
fault "a word lost where the link's word turns" $design ".in_valid(gate_valid), .in_word(gate_word), .in_cut(gate_cut), .in_easy" \
    ".in_valid(gate_valid && easy_met[1] == easy_met[0]), .in_word(gate_word), .in_cut(gate_cut), .in_easy" \
    "switch512_stream 0 4" "a sample is not the test pattern's"
fault "a block one word late where the link's word turned" $blocks "block_first <= next_index;" \
    "block_first <= next_index + (s3_easy != block_easy);" "switch512_stream 0 4" \
    "a block does not begin where the one before ended"
# the wide path
core=gateware/stream/rtl/stream_core.v
said=$(run narrow_full1024_noise 0 2 fault)
echo "with the path of 32 bits: $(echo "$said" | grep FAIL | head -1)"
case "$said" in *"FAIL"*"samples were dropped although the memory had room"*) ;;
    *) echo "FAIL: the check did not find it"; exit 1 ;; esac
fault "a block past the memory right behind another" $core \
    "buffer_free = !full_here[fill] && fill_at == 8'd0 && give_left == 3'd0" "buffer_free = !full_here[fill]" \
    "needed1024_noise 0 2" "although another waits behind it"
fault "a block past the memory that others wait in" $core "(!mem_ok || mem_empty) &&" "" "heldup1024_noise 0 4" \
    "the block number does not follow"
fault "no block past a memory that never calibrated" $core "(!mem_ok || mem_empty) &&" "mem_empty &&" \
    "gone1024_noise 0 4" "a frame that was asked for did not come"
fault "blocks into a memory that never calibrated" $core "else if (BYPASS == 0 || mem_ok) offering" "else offering" \
    "gone1024_noise 0 4" "the FIFO did not overflow without credits"
fault "rows that find the stage full" $core "&& staged != 8'd128" "" "needed512_noise 0 4" \
    "the FIFO did not overflow with too few credits"
fault "a start that leaves the stage" $core $'stage_in <= 8\'d0;\n                stage_out' "stage_out" \
    "needed512_trigger_noise 0 4" "the block number does not follow"
fault "a start the packer is not told of" $design ".restart(restart), .out_valid(row_valid)" \
    ".restart(1'b0), .out_valid(row_valid)" "needed512_trigger_noise 0 4" "the start does not end"
fault "a start that does not wait for the packer" $design "(PACKED == 0 || done_met[1])" "1'b1" \
    "needed512_trigger_noise 0 4" "the reference has"
fault "a drop that is not seen in the rows" $design "&& row_data[4]" "&& row_data[5]" "needed512_noise 0 4" \
    "do not show the memory's high-water mark"
echo "PASS: every fault is found"
