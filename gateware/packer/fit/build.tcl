# SPDX-License-Identifier: Apache-2.0
#
# Places and routes packed_encoder between three pins with Pango Design Suite's shell, for
# its size and speed (../README.md). No bitstream is made: this is not a design to load.
#
#   mkdir gateware/packer/build
#   pds_shell -file gateware/packer/fit/build.tcl -work_dir gateware/packer/build
#
# The work folder has to exist first. What the encoder costs is then in the log (the last
# "Device Utilization Summary"), and how fast it runs in report_timing/packer_fit_top.rtr.
# The channels are the default of WIDTH in packer_fit_top.v.

set here [file normalize [file dirname [info script]]]

add_design "$here/../rtl/packed_encoder.v"
add_design "$here/packer_fit_top.v"
add_constraint "$here/packer_fit.fdc"
set_arch -family Logos -device PGL22G -speedgrade -6 -package MBG324
compile -top_module packer_fit_top
synthesize -ads
dev_map
pnr
report_timing
