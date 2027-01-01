# SPDX-License-Identifier: Apache-2.0
#
# Stops a release build whose link to the MCU was not checked, or whose timing is missed
# (README.md, "The link's timing"). Sourced by build_needed.tcl and build_dla16.tcl after
# report_timing, in the work folder, where the suite keeps run.log and report_timing/.

proc text_of {name} {
    set file [open $name r]
    set text [read $file]
    close $file
    return $text
}

# The suite names every port that no constraint covers (Timing-4086 and -4087). Of the link's,
# three are left so on purpose: the MCU's ready and the credit line are false paths, and our
# ready has only a longest delay. They must be named too: if they are not, this script is not
# reading what it thinks it reads.
set link_open {}
foreach {all port} [regexp -all -inline {Timing-408[67]: Port '((?:from_mcu|to_mcu|mcu_data)\[\d+\])' is not constrained} [text_of run.log]] {
    lappend link_open $port
}
set link_open [lsort -unique $link_open]
if {$link_open ne {{from_mcu[3]} {from_mcu[4]} {to_mcu[3]}}} {
    error "check_link: the link's ports without a constraint are '$link_open', not from_mcu\[3\], from_mcu\[4\] and to_mcu\[3\]: see constraints/fast_memory.fdc"
}

set reports [glob -nocomplain report_timing/*.rtr]
set summaries 0
foreach name $reports {
    set text [text_of $name]
    if {[regexp {Design Summary\s*:\s*([^\n]*)} $text all summary]} {
        incr summaries
        if {[string trim $summary] ne "All Constraints Met."} {
            error "check_link: timing is missed: [string trim $summary] ($name)"
        }
        # The paths to the MCU exist only with its clock and the output delays.
        if {![regexp {mcu_clk\s+link_out_clk} $text]} {
            error "check_link: no path to the MCU is timed against link_out_clk ($name)"
        }
    }
}
if {$summaries != 1} { error "check_link: $summaries timing summaries among '$reports', not 1" }
