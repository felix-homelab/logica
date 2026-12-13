# SPDX-License-Identifier: Apache-2.0
#
# Builds the listen design with Pango Design Suite's shell (README.md):
#
#   mkdir gateware\listen\build
#   pds_shell.exe -file gateware/listen/build.tcl -work_dir gateware/listen/build
#
# The work folder has to exist first: without it the suite writes into its own program folder.
# The bitstream is then under the work folder, in generate_bitstream/. Nothing the suite
# writes is kept in the repository.

set here [file normalize [file dirname [info script]]]

add_design "$here/rtl/listen_top.v"
add_constraint "$here/constraints/listen.fdc"
set_arch -family Logos -device PGL22G -speedgrade -6 -package MBG324
compile -top_module listen_top
synthesize -ads
dev_map
pnr
report_timing
gen_netlist
gen_bit_stream -create_bin_file -unused_io_status UNUSED
