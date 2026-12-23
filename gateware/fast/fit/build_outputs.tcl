# SPDX-License-Identifier: Apache-2.0
#
# Places and routes fast_outputs on the output pins with Pango Design Suite's shell, for its size
# and speed (../README.md, "The outputs"). No bitstream is made: this is not a design to load.
#
#   mkdir gateware/fast/build-outputs
#   pds_shell -file gateware/fast/fit/build_outputs.tcl -work_dir gateware/fast/build-outputs
#
# The work folder has to exist first.

set here [file normalize [file dirname [info script]]]

add_design "$here/../rtl/fast_outputs.v"
add_design "$here/outputs_fit_top.v"
add_constraint "$here/outputs_fit.fdc"
set_arch -family Logos -device PGL22G -speedgrade -6 -package MBG324
compile -top_module outputs_fit_top
synthesize -ads
dev_map
pnr
report_timing
# The timing report, its paths with their slack, under a name the build server keeps (.rpt).
foreach f [glob -nocomplain report_timing/*.rtr] { file copy -force $f "$f.rpt" }
