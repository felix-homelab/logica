# SPDX-License-Identifier: Apache-2.0
#
# Adds a source with the macro WIDE_PATH defined (README.md, "The wide path"), for the builds that have the
# path: a copy in the work folder with the definition in front. Only a file added so sees it. The other
# builds add the sources as they are, which without the macro are what they were before the path.
proc add_wide {name} {
    set file [open $name r]
    set text [read $file]
    close $file
    set copy [file normalize "wide_[file tail $name]"]
    set file [open $copy w]
    puts $file "`define WIDE_PATH\n$text"
    close $file
    add_design $copy
}
