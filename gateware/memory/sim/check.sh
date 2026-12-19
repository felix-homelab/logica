#!/bin/bash
# SPDX-License-Identifier: Apache-2.0
#
# Runs the DDR3 FIFO's controller against our model of the memory, which fails on any broken
# rule of the memory's (README.md), then the stream design with every block through the FIFO
# and the model, whose blocks the reference decoder checks sample by sample (with
# SKIP_STREAM=1, not). Needs Icarus Verilog (iverilog, vvp) and, for the stream, cargo on the
# path. Run from the repository's root:
#
#   bash gateware/memory/sim/check.sh
#
# What it writes goes under target/memory-sim, which git does not keep.
set -e
work=target/memory-sim
mkdir -p "$work"
# three seeds, and the read data coming back sooner and later
for run in "1 6" "2 6" "3 12" "4 3"; do
    set -- $run
    iverilog -g2005 -P ddr3_fifo_tb.SEED=$1 -P ddr3_fifo_tb.READ_LATENCY=$2 -o "$work/tb.vvp" \
        gateware/memory/sim/ddr3_fifo_tb.v gateware/memory/sim/ddr3_model.v gateware/memory/rtl/ddr3_fifo.v
    out=$(cd "$work" && vvp -n tb.vvp)
    result=$(echo "$out" | grep -E "^(PASS|FAIL)" || true)
    echo "seed $1, read data after $2 clocks:"
    echo "$out" | grep -vE "^(PASS|FAIL|VCD)" | sed 's/^/  /'
    echo "  ${result:-FAIL: it said neither PASS nor FAIL}"
    case "$result" in PASS*) ;; *) exit 1 ;; esac
done
# the long test of the bench design: every bit right, one pin broken after the calibration
# and one broken from the start; one broken only in the words that try the calibration, which
# must then not pass; then writing and reading at once, every bit right
for run in "0 0" "1 0" "2 0" "3 0" "0 1"; do
    set -- $run
    broken=$1
    iverilog -g2005 -P memory_check_tb.BREAK=$1 -P memory_check_tb.MIXED=$2 -o "$work/check.vvp" \
        gateware/memory/sim/memory_check_tb.v gateware/memory/sim/ddr3_model.v \
        gateware/memory/rtl/ddr3_fifo.v gateware/memory/rtl/memory_check.v
    out=$(cd "$work" && vvp -n check.vvp)
    result=$(echo "$out" | grep -E "^(PASS|FAIL)" || true)
    echo "long test, one pin broken: $broken$([ "$2" = 1 ] && echo ", writing and reading at once")"
    echo "$out" | grep -vE "^(PASS|FAIL|VCD)|finish called" | sed 's/^/  /'
    echo "  ${result:-FAIL: it said neither PASS nor FAIL}"
    case "$result" in PASS*) ;; *) exit 1 ;; esac
done
# the strobe sweep of the bench design
iverilog -g2005 -P memory_check_tb.SWEEP=1 -o "$work/sweep.vvp" \
    gateware/memory/sim/memory_check_tb.v gateware/memory/sim/ddr3_model.v \
    gateware/memory/rtl/ddr3_fifo.v gateware/memory/rtl/memory_check.v
out=$(cd "$work" && vvp -n sweep.vvp)
result=$(echo "$out" | grep -E "^(PASS|FAIL)" || true)
echo "strobe sweep:"
echo "$out" | grep -vE "^(PASS|FAIL|VCD)|finish called" | sed 's/^/  /'
echo "  ${result:-FAIL: it said neither PASS nor FAIL}"
case "$result" in PASS*) ;; *) exit 1 ;; esac
# the start of the clocks and the PHY's cells, as it was and gated, on our stand-ins
iverilog -g2005 -s memory_start_tb -o "$work/start.vvp" \
    gateware/memory/sim/memory_start_tb.v gateware/memory/sim/start_models.v \
    gateware/memory/rtl/memory_clocks.v
out=$(cd "$work" && vvp -n start.vvp)
result=$(echo "$out" | grep -E "^(PASS|FAIL)" || true)
echo "the start of the clocks:"
echo "$out" | grep -vE "^(PASS|FAIL|VCD)|finish called" | sed 's/^/  /'
echo "  ${result:-FAIL: it said neither PASS nor FAIL}"
case "$result" in PASS*) ;; *) exit 1 ;; esac
# the stream design through the memory (sim/stream_memory_top.v): the stream design's own
# testbench, a sample every 3 clocks and every clock, and with a flush after 1,024 clocks;
# each with a block going past the memory while it is empty (ways 1), then with every block
# through it (0), with the memory never given to the design (2), and with the memory's reads
# held up now and then (3), so that blocks find a buffer free while the memory holds words.
# The testbench fails when no block, or a block, went a way that the run is about.
if [ "${SKIP_STREAM:-0}" != 1 ]; then
    # The last field: 1 a word to the MCU every 2 clocks of the link, 0 one in every clock.
    for run in "3 2000 1 16 1 1" "1 2000 1 16 1 1" "2 2001 0 16 1 1" "3 2000 1 10 1 1" \
               "3 2000 1 16 0 1" "1 2000 1 16 0 1" "3 2000 1 16 2 1" "1 2000 1 16 2 1" "3 2000 1 10 2 1" \
               "1 2000 1 16 3 1" \
               "3 2000 1 16 1 0" "1 2000 1 16 1 0" "1 2000 1 16 0 0" "1 2000 1 16 3 0"; do
        set -- $run
        iverilog -g2005 -DSTREAM_TOP=stream_memory_top -DMEMORY_WAYS=$5 -P stream_tb.DIVIDE=$1 -P stream_tb.START=$2 \
            -P stream_tb.MCU_CLOCK=$3 -P stream_tb.FLUSH_BITS=$4 -P stream_tb.HALF=$6 -o "$work/stream.vvp" \
            gateware/stream/sim/stream_tb.v gateware/memory/sim/stream_memory_top.v \
            gateware/memory/rtl/ddr3_fifo.v gateware/memory/sim/ddr3_model.v \
            gateware/stream/rtl/sample_window.v gateware/stream/rtl/stream_core.v \
            gateware/send/rtl/hspi_sender.v gateware/hear/rtl/hspi_receiver.v \
            gateware/packer/rtl/packed_encoder.v
        rm -f "$work"/blocks*.hex
        out=$(cd "$work" && vvp -n stream.vvp +blocks=blocks.hex +blocks2=blocks2.hex \
            +blocks3=blocks3.hex +blocks4=blocks4.hex +blocks5=blocks5.hex)
        result=$(echo "$out" | grep -E "^(PASS|FAIL)" || true)
        echo "stream with the memory (ways $5), a sample every $1 clocks, link on the $([ "$3" = 1 ] && echo "MCU's clock" || echo oscillator), flush after 2^$4 clocks, a word every $([ "$6" = 0 ] && echo clock || echo "2 clocks"):"
        echo "$out" | grep -E "^ways" | sed 's/^/  /'
        echo "  ${result:-FAIL: it said neither PASS nor FAIL}"
        case "$result" in PASS*) ;; *) exit 1 ;; esac
        for f in "$work"/blocks*.hex; do
            [ -s "$f" ] || continue
            decoded=$(cargo run -q -p logica-fnirsi-dla-protocol --example stream_check -- "$f" 2>&1 || true)
            echo "  $(basename "$f"): $decoded"
            case "$decoded" in PASS*) ;; *) exit 1 ;; esac
        done
    done
fi
