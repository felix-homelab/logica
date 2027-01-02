# SPDX-License-Identifier: Apache-2.0
#
# Builds the release design for the DLA-16 Plus (dla16/fast_dla16_top.v; issue #454) with Pango
# Design Suite's shell, as build_needed.tcl builds the DLA-32 Plus's (README.md, "The DLA-16 Plus"):
#
#   mkdir gateware\fast\build-dla16
#   pds_shell.exe -file gateware/fast/build_dla16.tcl -work_dir gateware/fast/build-dla16
#
# The bitstream is then under the work folder, in generate_bitstream/. Nothing the suite
# writes is kept in the repository.
set here [file normalize [file dirname [info script]]]

add_design "$here/dla16/fast_dla16_top.v"
add_design "$here/rtl/input_release.v"
add_design "$here/rtl/pin_release.v"
add_design "$here/rtl/fast_design.v"
add_design "$here/rtl/fast_clocks.v"
add_design "$here/dla16/dla16_inputs.v"
add_design "$here/rtl/fast_lanes.v"
add_design "$here/rtl/fast_divide.v"
add_design "$here/rtl/fast_modes.v"
add_design "$here/rtl/fast_trigger.v"
add_design "$here/rtl/trigger_gate.v"
add_design "$here/rtl/fast_report.v"
add_design "$here/dla16/dla16_report.v"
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

# The constraints: the release's without its inputs, and this model's inputs. Taken from the one
# file, so no output can be on another pin here than in the release.
proc lines_of {name} {
    set file [open $name r]
    set lines [split [read $file] "\n"]
    close $file
    return $lines
}
set kept {}
set left_out 0
foreach line [lines_of "$here/constraints/fast_memory.fdc"] {
    if {[string match "*p:input_a*" $line]} { incr left_out } else { lappend kept $line }
}
if {$left_out != 128} { error "the release's constraints have $left_out lines on its 32 inputs, not 128" }
# and the settings that let the pins go low once, of the inputs this model has
set released {}
foreach line [lines_of "$here/constraints/input_release.fdc"] {
    if {![regexp {p:input_a\[([0-9]+)\]} $line all input] || $input < 16} { lappend released $line }
}
set merged [file normalize dla16_merged.fdc]
set file [open $merged w]
puts $file [join [concat $kept [lines_of "$here/dla16/constraints.fdc"] $released] "\n"]
close $file
add_constraint $merged

set_arch -family Logos -device PGL22G -speedgrade -6 -package MBG324
compile -top_module fast_dla16_top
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
