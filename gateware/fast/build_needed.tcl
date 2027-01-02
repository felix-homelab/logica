# SPDX-License-Identifier: Apache-2.0
#
# Builds the design with changes when needed
# (rtl/fast_needed_top.v; issue #250) with Pango Design Suite's shell, as
# build_release.tcl builds the release's (README.md, "Changes when needed"):
#
#   mkdir gateware\fast\build-needed
#   pds_shell.exe -file gateware/fast/build_needed.tcl -work_dir gateware/fast/build-needed
#
# The bitstream is then under the work folder, in generate_bitstream/. Nothing the suite
# writes is kept in the repository.

set here [file normalize [file dirname [info script]]]

add_design "$here/rtl/fast_needed_top.v"
add_design "$here/rtl/input_release.v"
add_design "$here/rtl/pin_release.v"
add_design "$here/rtl/fast_design.v"
add_design "$here/rtl/fast_clocks.v"
add_design "$here/rtl/fast_inputs.v"
add_design "$here/rtl/fast_lanes.v"
add_design "$here/rtl/fast_divide.v"
add_design "$here/rtl/fast_modes.v"
add_design "$here/rtl/fast_trigger.v"
add_design "$here/rtl/trigger_gate.v"
add_design "$here/rtl/fast_report.v"
add_design "$here/rtl/fast_needed_report.v"
add_design "$here/rtl/fast_settings.v"
add_design "$here/rtl/fast_outputs.v"
add_design "$here/rtl/fast_light.v"
add_design "$here/rtl/word_fifo.v"
add_design "$here/rtl/plain_blocks.v"
add_design "$here/rtl/block_fifo.v"
add_design "$here/rtl/block_pass.v"
add_design "$here/../packer/rtl/changes_packer.v"
add_design "$here/../memory/rtl/memory_buffer.v"
add_design "$here/../memory/rtl/memory_clocks.v"
add_design "$here/../memory/rtl/memory_check.v"
add_design "$here/../memory/rtl/ddr3_fifo.v"
add_design "$here/../memory/rtl/ddr3_phy.v"
add_design "$here/../stream/rtl/stream_core.v"
add_design "$here/../stream/rtl/sample_clock.v"
add_design "$here/../stream/rtl/sample_window.v"
add_design "$here/../send/rtl/hspi_sender.v"
add_design "$here/../hear/rtl/hspi_receiver.v"
add_design "$here/../packer/rtl/packed_encoder.v"
add_constraint "$here/constraints/fast_memory.fdc"
add_constraint "$here/constraints/input_release.fdc"
set_arch -family Logos -device PGL22G -speedgrade -6 -package MBG324
compile -top_module fast_needed_top
synthesize -ads
dev_map
pnr
# With the setup, hold and clock-to-out of every port (README.md, "The link's timing").
report_timing -report_io_datasheet
source "$here/check_link.tcl"
# The timing report, its paths with their slack, under a name the build server keeps (.rpt).
foreach f [glob -nocomplain report_timing/*.rtr] { file copy -force $f "$f.rpt" }
gen_netlist
gen_bit_stream -create_bin_file -unused_io_status UNUSED
