#!/bin/bash
# SPDX-License-Identifier: Apache-2.0
#
# Runs the packer at a word a clock (rtl/word_packer.v) with words that begin a block (`in_cut`), in
# a simulator (sim/word_packer_tb.v): every block is decoded and compared with the words that went in,
# and bit for bit with sim/word_encoder_model.v; then that the check finds a fault, in copies of the
# packer with one thing wrong. Needs only Icarus Verilog (iverilog, vvp) on the path; check_words.sh
# has runs with cuts against the protocol crate's `WordEncoder`, which needs cargo. Run from the
# repository's root:
#
#   bash gateware/packer/sim/check_cut.sh               both; with "runs" or "faults" only those
#
# CUT_JOBS says how many run at a time (4). What it writes goes under target/packer-cut, which git
# does not keep.
set -e
what=${1:-both}
work=target/packer-cut
mkdir -p "$work"
packer=gateware/packer/rtl/word_packer.v

run() { # the name of the run, the packer, then the testbench's parameters as NAME=value
    local name=$1 source=$2 given=() one
    shift 2
    for one in "$@"; do given+=(-P "word_packer_tb.$one"); done
    iverilog -g2005 -s word_packer_tb "${given[@]}" -o "$work/$name.vvp" gateware/packer/sim/word_packer_tb.v \
        gateware/packer/sim/word_encoder_model.v "$source" || { echo "FAIL: it does not compile"; return; }
    (cd "$work" && vvp -n "$name.vvp" "+words=$name.words" "+blocks=$name.blocks") | grep -E "^(PASS|FAIL|cuts)" \
        || echo "FAIL: it said neither PASS nor FAIL"
    rm -f "$work/$name.vvp" "$work/$name.words" "$work/$name.blocks"
}

runs=()
# a cut after every number of words from 1 to 270, twice, on a change at every sample (plain), a
# change now and then (runs) and a bus: every place of a block, the full one too, nothing dropped
for width in 3 0 1 2; do
    for signal in 1 3 0; do runs+=("WIDTH=$width SIGNAL=$signal VALID=1 CUTS=1 WORDS=80000"); done
done
# the trigger's sample at every place of the word clock's K samples: the signal, which changes every
# 16 samples, moved by 0 to K - 1
for at in "3 1" "3 2" "3 3" "3 4" "3 5" "3 6" "3 7" "0 1" "0 2" "0 3" "1 1"; do
    runs+=("WIDTH=${at% *} SHIFT=${at#* } SIGNAL=3 PERIOD=16 VALID=1 CUTS=1 WORDS=80000")
done
for width in 3 0 1 2; do
    runs+=("WIDTH=$width SIGNAL=0 VALID=2 CUTS=3 WORDS=2000"        # every word, a block's time apart
           "WIDTH=$width SIGNAL=0 VALID=0 CUTS=3 WORDS=20000"       # every word in every clock: drops
           "WIDTH=$width SIGNAL=0 VALID=0 CUTS=2 WORDS=100000"      # at random, without room for all
           "WIDTH=$width SIGNAL=0 VALID=0 CUTS=2 ROOM=1 WORDS=100000"
           "WIDTH=$width SIGNAL=2 VALID=0 CUTS=5 WORDS=60000"       # with the flush by time, and beside it
           "WIDTH=$width SIGNAL=0 VALID=1 CUTS=1 FLUSH_BITS=7 WORDS=80000"
           "WIDTH=$width SIGNAL=1 VALID=1 CUTS=4 WORDS=250"         # one full block, then an empty last one
           "WIDTH=$width SIGNAL=3 VALID=0 CUTS=4 WORDS=1"
           "WIDTH=$width SIGNAL=1 VALID=0 CUTS=6 WORDS=750"         # right after a full plain block, a word a clock
           "WIDTH=$width SIGNAL=2 VALID=0 CUTS=6 WORDS=750")        # after 250 words of runs
done
# and without a cut
for width in 3 0 1 2; do
    runs+=("WIDTH=$width SIGNAL=0 VALID=1 WORDS=100000" "WIDTH=$width SIGNAL=1 VALID=0 WORDS=20000"
           "WIDTH=$width SIGNAL=0 VALID=0 ROOM=1 WORDS=100000")
done
runs+=("WIDTH=1 SIGNAL=2 VALID=0 FLUSH_BITS=17 WORDS=300000")       # a run longer than a token
if [ "$what" != faults ]; then
    jobs=${CUT_JOBS:-4}
    for ((first = 0; first < ${#runs[@]}; first += jobs)); do
        for ((at = first; at < first + jobs && at < ${#runs[@]}; at++)); do
            run "run$at" "$packer" ${runs[$at]} > "$work/run$at.said" 2>&1 &
        done
        wait
        for ((at = first; at < first + jobs && at < ${#runs[@]}; at++)); do
            echo "${runs[$at]}:"
            sed 's/^/    /' "$work/run$at.said"
            grep -q FAIL "$work/run$at.said" && exit 1
            grep -q PASS "$work/run$at.said" || exit 1
        done
    done
    echo "PASS: all ${#runs[@]} runs"
fi
[ "$what" = runs ] && exit 0

# a fault: what it is, the text it replaces and with what, the words the check must find it with,
# and the run
fault() {
    local text changed said
    text=$(cat "$packer")
    changed=${text//"$2"/"$3"}
    [ "$changed" != "$text" ] || { echo "FAIL: the fault \"$1\" is not in $packer any more"; exit 1; }
    printf '%s\n' "$changed" > "$work/fault.v"
    said=$(run fault "$work/fault.v" $5)
    echo "with a fault, $1: $(echo "$said" | grep -E '^(PASS|FAIL)')"
    case "$said" in *FAIL*"$4"*) ;; *) echo "FAIL: the check did not find it"; exit 1 ;; esac
}
sweep="WIDTH=0 SIGNAL=0 VALID=1 CUTS=1 WORDS=20000"
fault "a cut that is not taken" "&& !b_cut" "" "a block that does not come" "$sweep"
fault "a cut a word early" "b_cut <= a_cut" "b_cut <= in_cut" "" "$sweep"
fault "a cut taken only with room for runs" "!flush_due && !b_cut" "!flush_due && !(b_cut && !overflowed)" \
    "a block that does not come" "$sweep"
fault "the mark left out" "block_trigger <= b_cut" "block_trigger <= 1'b0" "a word is not the model's" "$sweep"
fault "the mark on the block after too" "block_trigger <= b_cut" "block_trigger <= b_cut || block_trigger" \
    "a word is not the model's" "WIDTH=0 SIGNAL=1 VALID=1 CUTS=4 WORDS=1000"
fault "the mark on an empty last block" "<= in_block && block_trigger" "<= block_trigger" \
    "a word is not the model's" "WIDTH=0 SIGNAL=1 VALID=1 CUTS=4 WORDS=250"
fault "a drop at a cut not said" "drop_owed <= 1'b1" "drop_owed <= !b_cut" "a word is not the model's" \
    "WIDTH=0 SIGNAL=0 VALID=0 CUTS=3 WORDS=2000"
fault "a cut into the slot of the block that goes" "target = in_block ? !fill : fill" "target = fill" "" "$sweep"
fault "room for a token too many" "PAYLOAD_WORDS - 8'd4;" "PAYLOAD_WORDS - 8'd3;" "a word is not the model's" \
    "WIDTH=0 SIGNAL=3 PERIOD=6 VALID=1 WORDS=20000"
fault "a run a word too long" "33'h0_0000_FFFC" "33'h0_0000_FFFE" "a word is not the model's" \
    "WIDTH=1 SIGNAL=2 VALID=0 FLUSH_BITS=17 WORDS=60000"
echo "PASS: every fault is found"
