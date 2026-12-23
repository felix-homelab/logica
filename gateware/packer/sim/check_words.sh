#!/bin/bash
# SPDX-License-Identifier: Apache-2.0
#
# Runs the packer at a word a clock (rtl/word_packer.v) in a simulator (sim/word_packer_tb.v) for
# every width and signal, also with words that begin a block (`in_cut`; check_cut.sh has many more
# of those), and checks what came out against the protocol crate's reference
# (`packer_check`: every sample decoded, and bit for bit with `packed::WordEncoder` when nothing
# was dropped). Needs cargo and Icarus Verilog on the path. Run from the repository's root:
#
#   bash gateware/packer/sim/check_words.sh
#
# What it writes goes under target/packer-sim, which git does not keep.
set -e
work=target/packer-sim
mkdir -p "$work"
cargo build -q -p logica-fnirsi-dla-protocol --example packer_check
checker=target/debug/examples/packer_check
# a block goes out 2^12 clocks after its first word (2^17 on the FPGA), so that a signal that
# stands still makes blocks within the run; one run with 2^17, where a run of 16 lanes grows past
# the longest token (2^16 samples) and is cut
names=("8 lanes" "16 lanes" "32 lanes" "4 lanes")
signals=("a bus: still, slow and busy in turn" "every sample changes" "nothing changes" "a change every 37 samples")
# width signal valid room words [flush bits] [cuts, as the testbench's CUTS]. At a word every clock a run of plain blocks drops a few words
# a block (256 words out for 250 in) and is checked sample by sample; with words in some clocks
# only, and where the signal packs, bit for bit as well.
runs=()
for width in 3 0 1 2; do
    runs+=("$width 0 1 0 100000" "$width 1 1 0 20000" "$width 2 0 0 120000" "$width 3 0 0 60000"
           "$width 0 0 0 100000" "$width 1 0 0 20000" "$width 0 0 1 100000")
done
runs+=("1 2 0 0 300000 17")
# with cuts: after every number of words, plain and runs; at random with drops; beside the flush
for width in 3 0 1 2; do
    runs+=("$width 1 1 0 80000 12 1" "$width 3 1 0 80000 12 1" "$width 0 0 0 100000 12 2" "$width 2 0 0 60000 12 5")
done
for run in "${runs[@]}"; do
    set -- $run
    flush_bits=${6:-12}
    cuts=${7:-0}
    iverilog -g2005 -P word_packer_tb.WIDTH=$1 -P word_packer_tb.SIGNAL=$2 -P word_packer_tb.VALID=$3 \
        -P word_packer_tb.ROOM=$4 -P word_packer_tb.WORDS=$5 -P word_packer_tb.FLUSH_BITS=$flush_bits -P word_packer_tb.CUTS=$cuts \
        -o "$work/tb.vvp" gateware/packer/sim/word_packer_tb.v gateware/packer/sim/word_encoder_model.v \
        gateware/packer/rtl/word_packer.v
    tag="$1$2$3$4$flush_bits$cuts"
    result=$(cd "$work" && vvp -n tb.vvp +words=words$tag.hex +blocks=blocks$tag.hex | grep -E "^(PASS|FAIL)" || true)
    what="${names[$1]}, ${signals[$2]}"
    [ "$3" = 1 ] && what="$what, words in some clocks only"
    [ "$4" = 1 ] && what="$what, the FIFO without room for stretches"
    [ "$flush_bits" != 12 ] && what="$what, blocks out after 2^$flush_bits clocks"
    [ "$cuts" != 0 ] && what="$what, with cuts ($cuts)"
    echo "$what: ${result:-FAIL: it said neither PASS nor FAIL}"
    case "$result" in PASS*) ;; *) exit 1 ;; esac
    said=$("$checker" "$work/words$tag.hex" "$work/blocks$tag.hex" $((1 << flush_bits)))
    echo "  $said"
    case "$said" in PASS*) ;; *) exit 1 ;; esac
    # with words in some clocks only, the sender keeps up: nothing is dropped, and the blocks are
    # the reference's
    if [ "$3" = 1 ]; then
        case "$said" in *"bit for bit"*) ;; *) echo "  FAIL: not compared bit for bit"; exit 1 ;; esac
    fi
    if [ "$4" = 1 ]; then
        case "$said" in *", 0 dropped and said"*) echo "  FAIL: the stretches without room dropped nothing"; exit 1 ;; esac
    fi
done
echo "PASS: every run"
