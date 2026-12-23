# SPDX-License-Identifier: Apache-2.0
#
# Places and routes changes_packer between three pins, as build.tcl does packed_encoder, for its
# size and speed at 125 MHz (../README.md). No bitstream is made: this is not a design to load.
#
#   mkdir gateware/packer/build-changes
#   pds_shell -file gateware/packer/fit/build_changes.tcl -work_dir gateware/packer/build-changes

set here [file normalize [file dirname [info script]]]

add_design "$here/../rtl/word_packer.v"
add_design "$here/../rtl/changes_packer.v"
add_design "$here/words_fit_top.v"
add_constraint "$here/words_fit.fdc"
set_arch -family Logos -device PGL22G -speedgrade -6 -package MBG324
compile -top_module changes_fit_top
synthesize -ads
dev_map
pnr
report_timing
# The timing report under a name the build server keeps (.rpt).
foreach f [glob -nocomplain report_timing/*.rtr] { file copy -force $f "$f.rpt" }
