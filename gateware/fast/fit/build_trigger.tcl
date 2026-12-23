# SPDX-License-Identifier: Apache-2.0
#
# Places and routes fast_trigger between three pins with Pango Design Suite's shell, for its size
# and speed (../README.md, "The trigger"). No bitstream is made: this is not a design to load.
#
#   mkdir gateware/fast/build-trigger
#   pds_shell -file gateware/fast/fit/build_trigger.tcl -work_dir gateware/fast/build-trigger
#
# The work folder has to exist first.

set here [file normalize [file dirname [info script]]]

add_design "$here/../rtl/fast_trigger.v"
add_design "$here/trigger_fit_top.v"
add_constraint "$here/trigger_fit.fdc"
set_arch -family Logos -device PGL22G -speedgrade -6 -package MBG324
compile -top_module trigger_fit_top
synthesize -ads
dev_map
pnr
report_timing
# The timing report, its paths with their slack, under a name the build server keeps (.rpt).
foreach f [glob -nocomplain report_timing/*.rtr] { file copy -force $f "$f.rpt" }
