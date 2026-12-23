---
name: logica-soak
description: Start, check, stop and summarise Logica's three long soaks (hardware stream, software through the virtual analyser, fuzz loop). Use for "soak", "long run", "overnight test", "is the soak still running".
---

# The three soaks

Their harnesses live outside the repository, in a dated folder under the sibling folder
`../logica-local/` (for example `../logica-local/soak-2026-12-18/`; it may not exist on your
machine, and then there is no soak to manage). Read the README there first; copy nothing from
`logica-local` into the repo. Each appends to its
own logs and keeps the Mac awake with `caffeinate`. Binaries are copies of `target/release`, so
rebuilding does not disturb a run.

## 1. Hardware stream soak (folder root)

Loads our memory design, then every cycle (about 95 s) streams 100 MS/s 32 channels (17 GB), other
rates, a trigger and bursts, and checks every block and sample with the reference decoder.
- Check: `bash <root>/check.sh` (alive?, totals over `runs.jsonl`, per-test counts, problems);
  `summary.txt` last line is PASS or FAILURES; `soak.log` has the events.
- Stop: `touch <root>/STOP` (ends after the current command, at most about 80 s).
- Restart after a death: `cd <root> && rm -f STOP && SOAK_HOURS=<hours left> nohup /usr/bin/caffeinate -ims python3 soak.py > nohup.out 2>&1 &`
- Fail means: a relay exits non-zero, a block is lost, a trigger lands wrong. Samples "dropped and
  said so" (host slower than the stream) are NOTE lines, not failures.
- **While it runs, nothing else touches the analyser**: no `dla_fw`, `dla_probe`, `dla_check`, no
  engine with USB on. Test for it first: `pgrep -fl soak.py`. If the analyser is gone from USB
  (`system_profiler SPUSBHostDataType` shows no product `0x5537`) a person must look; do not recover it
  from software.

## 2. Software soak (`software/`)

`logica-vla` (port 7188) feeds `logica mcp --headless` with `LOGICA_USB=0`; no USB. Each cycle
connects, captures, decodes, saves a `.lacap`, reopens and compares fingerprints.
- Check: `cat software/status.txt`; `python3 software/trend.py` (memory and fd trend, failures);
  `tail -3 software/soak.out`; `ps -p $(cat software/soak.pid)`.
- Stop: `touch software/STOP` (or `kill $(cat software/soak.pid)`).
- Start (from `software/`): `rm -f STOP; python3 soak.py --detach --until YYYY-MM-DDTHH:MM --start-cycle <last cycle>`.
  Self-test of the failure detection: `python3 soak.py --root <scratch> --cycles 7 --inject-mismatch 3`.
- Failures: `software/failures.log`; the cycle's file is kept in `software/failed/cycle-N/`.

## 3. Fuzz soak (`fuzz/`)

`fuzz/soak.sh` loops the formats, core, protocols, stream, undo and MCP tests in release mode, in
its own worktree `fuzz/src`, with a new seed per round.
- Check: `cat fuzz/results.log`; `ls fuzz/failures`; `pgrep -fl soak.sh`.
- Stop: `touch fuzz/STOP` (ends after the current test). Failure files `failures/<n>.txt` hold the
  output; the seed is in `results.log`. Then follow `logica-fuzz` to replay it.

## Summarise

Report for each: still running or ended, runtime, cycles or rounds, passes, failures, NOTE counts,
the last failure line with its seed or cycle, and what is not covered (the software soak has no
real USB, window, HTTP MCP, triggers or buffer mode). Stop only soaks you started yourself, by
the STOP file or the pid in their own pid file.
