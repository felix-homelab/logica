# SPDX-License-Identifier: Apache-2.0
#
# Builds the memory's bench design with Pango Design Suite's shell (README.md):
#
#   mkdir gateware\memory\build
#   pds_shell.exe -file gateware/memory/build.tcl -work_dir gateware/memory/build
#
# The work folder has to exist first: without it the suite writes into its own program folder.
# The bitstream is then under the work folder, in generate_bitstream/. Nothing the suite
# writes is kept in the repository.

set here [file normalize [file dirname [info script]]]

add_design "$here/rtl/memory_top.v"
add_design "$here/rtl/memory_clocks.v"
add_design "$here/rtl/memory_sweep.v"
add_design "$here/rtl/memory_check.v"
add_design "$here/rtl/ddr3_fifo.v"
add_design "$here/rtl/ddr3_phy.v"
add_design "$here/../stream/rtl/stream_core.v"
add_design "$here/../stream/rtl/sample_window.v"
add_design "$here/../send/rtl/hspi_sender.v"
add_design "$here/../hear/rtl/hspi_receiver.v"
add_design "$here/../packer/rtl/packed_encoder.v"
add_constraint "$here/constraints/memory.fdc"
set_arch -family Logos -device PGL22G -speedgrade -6 -package MBG324
compile -top_module memory_top
synthesize -ads
dev_map
pnr
report_timing
# The timing report, its paths with their slack, under a name the build server keeps (.rpt).
foreach f [glob -nocomplain report_timing/*.rtr] { file copy -force $f "$f.rpt" }
gen_netlist
gen_bit_stream -create_bin_file -unused_io_status UNUSED
