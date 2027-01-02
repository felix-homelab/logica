# SPDX-License-Identifier: Apache-2.0
#
# Places and routes wide_packer between four pins, as build.tcl does packed_encoder, for its size and
# speed at 125 MHz and its sender's at 100 (../README.md). No bitstream is made: this is not a design to load.
#
#   mkdir gateware/packer/build-wide
#   pds_shell -file gateware/packer/fit/build_wide.tcl -work_dir gateware/packer/build-wide

set here [file normalize [file dirname [info script]]]

add_design "$here/../rtl/changes_blocks.v"
add_design "$here/../rtl/wide_sender.v"
add_design "$here/../rtl/wide_packer.v"
add_design "$here/wide_fit_top.v"
add_constraint "$here/wide_fit.fdc"
set_arch -family Logos -device PGL22G -speedgrade -6 -package MBG324
compile -top_module wide_fit_top
synthesize -ads
dev_map
pnr
report_timing
# The timing report under a name the build server keeps (.rpt).
foreach f [glob -nocomplain report_timing/*.rtr] { file copy -force $f "$f.rpt" }
