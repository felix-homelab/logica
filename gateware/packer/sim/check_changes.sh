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
#   bash gateware/packer/sim/check_changes.sh wide      the same for the packer that sends 128 bits a
#                                                       clock (rtl/wide_packer.v), with "runs" or "faults"
#                                                       after it only those
#
# The wide packer also runs with a restart in the middle of a capture before each capture, and has
# faults of its own: in the checksum, in its rows, and in how its slots cross the clocks.
#
# CHANGES_JOBS says how many run at a time (4). What it writes goes under target/packer-changes,
# which git does not keep.
set -e
wide=0
if [ "$1" = wide ]; then wide=1; shift; fi
what=${1:-both}
work=target/packer-changes
[ "$wide" = 1 ] && work=target/packer-wide
rm -rf "$work"
mkdir -p "$work"
packer=gateware/packer/rtl/changes_packer.v
if [ "$wide" = 1 ]; then    # its parts in one file, for the faults
    packer=$work/wide.v
    cat gateware/packer/rtl/{changes_blocks,wide_sender,wide_packer}.v > "$packer"
fi
cargo build -q -j 4 -p logica-fnirsi-dla-protocol --example changes_vectors --example changes_check
tools=target/debug/examples

# (the last: 128 times the packer's `easy_from`, with words that say in stretches that the link keeps up)
run() { # a name, the packer, the channels, the flush's bits, 1 for a FIFO without room for stretches
    # (r: with room, and a restart before each capture)
    local name=$1 source=$2 channels=$3 flush=$4 room=$5 plain=${6:-} width=3 fold=0 restart=0 said
    [ "$room" = r ] && restart=1 && room=0
    case $channels in 8) width=0 ;; 16) width=1 ;; 32) width=2 ;; 2) fold=1 ;; 1) fold=2 ;; esac
    mkdir -p "$work/$name"
    "$tools/changes_vectors" "$channels" "$flush" "$work/$name" ${plain:+"$plain"} > "$work/$name/held"
    iverilog -g2005 -s changes_packer_tb -P changes_packer_tb.WIDE="$wide" -P changes_packer_tb.RESTART=$restart \
        -P changes_packer_tb.WIDTH=$width -P changes_packer_tb.FOLD=$fold \
        -P changes_packer_tb.ROOM="$room" -P changes_packer_tb.FLUSH_BITS="$flush" \
        -P changes_packer_tb.PLAIN_FROM="${plain:-1920}" -o "$work/$name/tb.vvp" \
        gateware/packer/sim/changes_packer_tb.v "$source" || { echo "FAIL: it does not compile"; return; }
    said=$(cd "$work/$name" && vvp -n tb.vvp | grep -E "^(PASS|FAIL)" || echo "FAIL: it said neither PASS nor FAIL")
    echo "$said"
    if [ "$room" = 1 ]; then
        case "$said" in PASS*)
            "$tools/changes_check" "$channels" "$flush" "$work/$name/went.hex" "$work/$name/came.hex" \
                ${plain:+"$plain"} || true ;;
        esac
    else
        echo "  the vectors: $(cat "$work/$name/held")"
    fi
    rm -rf "${work:?}/$name"
}

# channels, the flush's bits (17 on the FPGA; 12 here, so that a run has many blocks), room. With 17
# the longest gaps there are codes for
runs=("4 12 0" "8 12 0" "16 12 0" "32 12 0" "2 12 0" "1 12 0" "8 17 0" "2 17 0"
      "4 12 1" "8 12 1" "16 12 1" "32 12 1" "2 12 1" "1 12 1"
      "4 12 0 512" "8 12 0 512" "16 12 0 1024" "32 12 0 256" "2 12 0 512" "1 12 0 128" "8 17 0 512"
      "4 12 1 512" "8 12 1 512" "32 12 1 512" "1 12 1 256" "8 12 0 1920")
[ "$wide" = 1 ] && runs+=("4 12 r" "8 12 r" "16 12 r" "32 12 r" "2 12 r" "1 12 r")
jobs=${CHANGES_JOBS:-4}
if [ "$what" != faults ]; then
    for ((first = 0; first < ${#runs[@]}; first += jobs)); do
        for ((at = first; at < first + jobs && at < ${#runs[@]}; at++)); do
            # shellcheck disable=SC2086 # the run's words are its arguments
            run "run$at" "$packer" ${runs[$at]} > "$work/run$at.said" 2>&1 &
        done
        wait
        for ((at = first; at < first + jobs && at < ${#runs[@]}; at++)); do
            read -r channels flush room plain <<< "${runs[$at]}"
            with="" passes=1
            [ "$room" = 1 ] && with=", without room for stretches" passes=2
            [ "$room" = r ] && with=", with restarts"
            echo "$channels channels, a flush of 2^$flush clocks$with${plain:+, plain from $plain groups while the link keeps up}:"
            sed 's/^/    /' "$work/run$at.said"
            grep -q FAIL "$work/run$at.said" && exit 1
            [ "$(grep -c PASS "$work/run$at.said")" = $passes ] || exit 1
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
    # (perl: the Mac's bash takes half a minute to replace a text in a file of this size)
    changed=$(from=$2 to=$3 perl -0pe 's/\Q$ENV{from}\E/$ENV{to}/g' "$packer")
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
fault "a link that never keeps up" "block_easy <= s3_easy" "block_easy <= 1'b0" "8 12 0 512"
fault "a link that keeps up at a block's end" "block_easy && used" "s3_easy && used" "8 12 0 512"
fault "a limit one step too low" "used[10:7] >= easy_from" "used[10:7] >= easy_from - 4'd1" "8 12 0 512"
fault "a limit that is not reached at it" "used[10:7] >= easy_from" "used[10:7] > easy_from" "8 12 0 512"
fault "a word that keeps the link's word of the one before" "s2_easy <= s1_easy" "if (!s1_valid) s2_easy <= s1_easy" "8 12 0 512"
if [ "$wide" = 1 ]; then
    fault "a checksum that shifts a word too few" "crc32_row({96'd0, c_first ? 32'd0 : crc})" \
        "crc32_row({64'd0, c_first ? 32'd0 : crc, 32'd0})" "8 12 0"
    fault "a checksum with another start" "b_first ? BEFORE : b_before" "b_before" "8 12 0"
    fault "a checksum without the row before's last word" "if (b_valid) b_before <= b_row[127:96]" \
        "b_before <= 32'd0" "8 12 0"
    fault "two rows swapped" "row = at - 6'd1" "row = (at - 6'd1) ^ 6'd1" "8 12 0"
    fault "two words of a row swapped" "changes_at[0] == n / 2" "changes_at[0] != n / 2" "8 12 0"
    fault "a slot freed as its block begins" "if (turn) sent" "if (reads && at == 6'd0) sent" "8 12 1"
    fault "a slot sent before it is whole" "(made_seen[slot] ^ sent[slot]) && !turn" "!turn" "8 12 0"
    fault "a slot filled before it is free" "new_block = needs_block && !slot_full[target]" \
        "new_block = needs_block && (!slot_full[target] || words[7])" "8 12 1"
    fault "a queue that runs over" "queued <= 5'd7" "queued <= 5'd11" "8 12 1"
    fault "the slots not begun again after a capture" "slot <= last ? {SLOT_BITS{1'b0}} : slot + 1'b1" \
        "slot <= slot + 1'b1" "8 12 0"
    fault "the numbers not begun again after a capture" "number <= last ? 32'd0 : number + 32'd1" \
        "number <= number + 32'd1" "8 12 0"
    fault "the first word of changes from the wrong RAM" "|| a_second && i == 0" "" "8 12 0"
    fault "a word too many of a block" "{row, i[1:0]} < used" "{row, i[1:0]} <= used" "8 12 0"
    fault "a restart that drops no slot" "turn = restart ? due : reads" "turn = reads" "8 12 r"
    fault "a restart that leaves the queue" "queued <= 5'd0;" "" "8 12 r"
fi
[ ${#started[@]} = 0 ] || found
echo "PASS: every fault is found ($faults)"
