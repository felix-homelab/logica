#!/bin/bash
# SPDX-License-Identifier: Apache-2.0
#
# Runs the trial packer of blocks of changes (rtl/changes_packer.v) in a simulator
# (sim/changes_packer_tb.v) for 4, 8, 16 and 32 channels and the folds of 2 and 1, and compares every
# word of its blocks with the protocol crate's reference, `packed::ChangesEncoder`: once with words
# that leave it time (`changes_vectors`), once with a FIFO without room for stretches, so that words
# are dropped (`changes_check`). Then that the check finds a fault, in copies of the packer with one
# thing wrong. Needs cargo and Icarus Verilog on the path. Run from the repository's root:
#
#   bash gateware/packer/sim/check_changes.sh           both; with "runs" or "faults" only those
#
# CHANGES_JOBS says how many run at a time (4). What it writes goes under target/packer-changes,
# which git does not keep.
set -e
what=${1:-both}
work=target/packer-changes
rm -rf "$work"
mkdir -p "$work"
packer=gateware/packer/rtl/changes_packer.v
cargo build -q -j 4 -p logica-fnirsi-dla-protocol --example changes_vectors --example changes_check
tools=target/debug/examples

run() { # a name, the packer, the channels, the flush's bits, 1 for a FIFO without room for stretches
    local name=$1 source=$2 channels=$3 flush=$4 room=$5 width=3 fold=0 said
    case $channels in 8) width=0 ;; 16) width=1 ;; 32) width=2 ;; 2) fold=1 ;; 1) fold=2 ;; esac
    mkdir -p "$work/$name"
    "$tools/changes_vectors" "$channels" "$flush" "$work/$name" > "$work/$name/held"
    iverilog -g2005 -s changes_packer_tb -P changes_packer_tb.WIDTH=$width -P changes_packer_tb.FOLD=$fold \
        -P changes_packer_tb.ROOM="$room" -P changes_packer_tb.FLUSH_BITS="$flush" -o "$work/$name/tb.vvp" \
        gateware/packer/sim/changes_packer_tb.v "$source" || { echo "FAIL: it does not compile"; return; }
    said=$(cd "$work/$name" && vvp -n tb.vvp | grep -E "^(PASS|FAIL)" || echo "FAIL: it said neither PASS nor FAIL")
    echo "$said"
    if [ "$room" = 1 ]; then
        case "$said" in PASS*)
            "$tools/changes_check" "$channels" "$flush" "$work/$name/went.hex" "$work/$name/came.hex" || true ;;
        esac
    else
        echo "  the vectors: $(cat "$work/$name/held")"
    fi
    rm -rf "${work:?}/$name"
}

# channels, the flush's bits (17 on the FPGA; 12 here, so that a run has many blocks), room. With 17
# the longest gaps there are codes for
runs=("4 12 0" "8 12 0" "16 12 0" "32 12 0" "2 12 0" "1 12 0" "8 17 0" "2 17 0"
      "4 12 1" "8 12 1" "16 12 1" "32 12 1" "2 12 1" "1 12 1")
jobs=${CHANGES_JOBS:-4}
if [ "$what" != faults ]; then
    for ((first = 0; first < ${#runs[@]}; first += jobs)); do
        for ((at = first; at < first + jobs && at < ${#runs[@]}; at++)); do
            # shellcheck disable=SC2086 # the run's words are its arguments
            run "run$at" "$packer" ${runs[$at]} > "$work/run$at.said" 2>&1 &
        done
        wait
        for ((at = first; at < first + jobs && at < ${#runs[@]}; at++)); do
            read -r channels flush room <<< "${runs[$at]}"
            echo "$channels channels, a flush of 2^$flush clocks$([ "$room" = 1 ] && echo ", without room for stretches"):"
            sed 's/^/    /' "$work/run$at.said"
            grep -q FAIL "$work/run$at.said" && exit 1
            [ "$(grep -c PASS "$work/run$at.said")" = $((1 + room)) ] || exit 1
        done
    done
    echo "PASS: all ${#runs[@]} runs"
fi
[ "$what" = runs ] && exit 0

# a fault: what it is, the text it replaces and with what, and the run that must find it. They run
# $jobs at a time; `found` waits for those started and looks at what they said
faults=0
started=()
found() {
    local at said
    wait
    for at in "${started[@]}"; do
        said=$(cat "$work/fault$at.said")
        echo "with a fault, $(cat "$work/fault$at.what"): $(echo "$said" | grep -E '^(PASS|FAIL)' | tail -1)"
        case "$said" in
            *"does not compile"* | *neither*) exit 1 ;;
            *FAIL*) ;;
            *) echo "FAIL: the check did not find it"; exit 1 ;;
        esac
    done
    started=()
}
fault() {
    local text changed
    text=$(cat "$packer")
    changed=${text//"$2"/"$3"}
    [ "$changed" != "$text" ] || { echo "FAIL: the fault \"$1\" is not in $packer any more"; exit 1; }
    printf '%s\n' "$changed" > "$work/fault$faults.v"
    echo "$1" > "$work/fault$faults.what"
    # shellcheck disable=SC2086
    run "fault$faults" "$work/fault$faults.v" $4 > "$work/fault$faults.said" 2>&1 &
    started+=("$faults")
    faults=$((faults + 1))
    [ ${#started[@]} -lt "$jobs" ] || found
}
fault "a cut that is not taken" "&& !s3_cut" "" "8 12 0"
fault "the trigger's mark left out" "block_trigger <= s3_cut" "block_trigger <= 1'b0" "8 12 0"
fault "a flush a clock late" "age <= {(FLUSH_BITS+1){1'b0}} + 1'b1" "age <= {(FLUSH_BITS+1){1'b0}}" "8 12 0"
fault "a gap of 12 as a short one" "gap[3:0] == 4'd11" "gap[3:0] == 4'd12" "8 12 0"
fault "the longest gaps without their highest bit" "{3'b111, gap[16]}" "4'b1110" "8 17 0"
fault "a long gap written over what is before it" "h_at <= used[3:0] + (gap_kind == 2'd0 ? 4'd0 : {1'b0, gap_takes})" \
    "h_at <= used[3:0]" "16 12 0"
fault "a change known from the block before" "s3_as_last && have_last" "s3_as_last" "8 12 0"
fault "the one before the last known too early" "have_before <= have_last" "have_before <= 1'b1" "8 12 0"
fault "a fold compared as 4 lanes" "3'd2 - {1'b0, fold}" "3'd2" "2 12 0"
fault "32 channels compared as 16" "default: earlier = s1_word;" "default: earlier = {in_word[15:0], s1_word[31:16]};" "32 12 0"
fault "a block that saves little as changes" "saves_little = &used[10:7]" "saves_little = &used[10:6]" "8 12 0"
fault "a block full too early" "full = &used[10:6]" "full = &used[10:7]" "8 12 0"
fault "a plain block of 250 words that goes on" "at_250 <= plain_live && words[7:0] == 8'd249" "at_250 <= 1'b0" "8 12 0"
fault "a word that is not full at the end left out" "c_full[1] <= b_end || b_to[4]" "c_full[1] <= b_to[4]" "8 12 0"
fault "groups for the word after next to the wrong one" "e_next[0] <= {3{d_round[0]}} & d_past" "e_next[0] <= 3'd0" "8 12 0"
fault "two groups that change places" "b_order[i4] <= below" "b_order[i4] <= below ^ {2'd0, i4 == 7}" "8 12 0"
fault "a drop that is not said" "drop_owed <= 1'b1" "drop_owed <= 1'b0" "8 12 1"
fault "a mark that outlives its dropped word" "block_trigger <= s3_cut" "block_trigger <= s3_cut || drop_owed" "8 12 1"
[ ${#started[@]} = 0 ] || found
echo "PASS: every fault is found ($faults)"
