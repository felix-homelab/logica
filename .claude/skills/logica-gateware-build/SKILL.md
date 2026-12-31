---
name: logica-gateware-build
description: Build and simulate a gateware design with the pds-build MCP server (Pango Design Suite on the maintainer's build server). Use for "build the bitstream", "simulate the design", "timing", "pds-build".
---

# Gateware builds on the pds-build server

Nothing here is installed on a device by building. Loading a result is `logica-bench`.

1. **Project ref.** Read `project` from `.pds-build.json` in the working folder if the file exists
   (there is none in the repository at the time of writing); otherwise call `list_projects` and
   use the one ref it offers. Never look for or print the bearer token; it lives in the MCP config.
2. **Server.** `get_server_status` (a build that stays queued usually means no runner is online);
   `list_pds_versions`. The maintainer sometimes takes the server down for updates: when told,
   cancel running builds and wait.
3. **Simulate first.** Run the design's local check where it exists: `bash gateware/<design>/sim/check.sh`
   (designs with one: fast, hear, inputs, memory, packer, stream; needs Icarus Verilog). To simulate on
   the server, `submit_build` or `create_upload_link` with `kind: "sim"`, `sim_files` (ordered
   Verilog paths or globs, testbench included), optional `sim_top`, `sim_pass_text`. It fails on a
   compile error, `$error`, `$fatal` or a testbench that never calls `$finish`. The server image has
   no cargo, so checks against the Rust reference decoder stay local.
4. **Build.** A design is built with its `build.tcl` under `gateware/<design>/` (a script path
   relative to the project root). Pushed commit: `submit_build`. Local, unpushed work: pack it with
   `tar -czf p.tar.gz --exclude=.git -C <folder> .`, `create_upload_link`, upload the archive, or
   use `submit_directory` from the local bridge if it is offered. The archive needs a second
   top-level entry (a small `ABOUT.txt`) beside `gateware/`, or the folder is stripped and the build
   fails with "build script ... not found". It also has to hold the folders the design adds
   (`gateware/stream`, `gateware/send`, ... see the design's README).
5. **Up to 4 builds in parallel**: submit independent variants together, then `wait_for_build` on
   each (repeat while `finished` is false). If timing misses by little, offer `seeds` (for example 4).
   On failure read `get_build_log`; a license error is a server problem, not the design's.
6. **Fetch at once.** On success `get_download_link` per artifact and download within 60 seconds
   (`curl -o <file> <url>`), to a git-ignored place such as `target/pds-build/<build>/`. Record the
   build number, SHA-256, and from `get_build` the timing (met, WNS and so on) and resources.
7. **Where the result goes.** Not the bitstream: the repository keeps sources, constraints and
   `build.tcl`. The design's README gets the build number, date, timing slack and what ran, and
   `docs/progress.md` moves a line if it does. Library files of the suite read on the server are
   facts only, recorded in the design's `PROVENANCE.md`.

A release's bitstream is not built this way but with `scripts/gateware-build.mjs` (`RELEASING.md`,
"The DLA's FPGA design"), which the release workflows run once the maintainer has approved it.

Run long waits as background tasks and carry on with other work.
