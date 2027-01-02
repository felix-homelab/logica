---
name: logica-verify
description: Run the full Logica definition of done on a branch or on main and report what was verified. Use for "verify", "is it done", "run all checks", "check the branch".
---

# Definition of done, in order

Run from the repository root, with `-j 4` (`-j 2` when more than three agents run). Stop at the first
red step and report it; fixing is a separate job. Skip a step only if the change cannot touch it, and
say so. "On this Mac or on the build server" below says which steps can run elsewhere.

1. **State.** `git status --short`, `git branch --show-current`, `git log --oneline main..HEAD`.
   Proves what is being checked. Each commit header must be at most 72 characters.
2. **Format.** `cargo fmt --all --check`. Proves the style rule.
3. **Lints.** `cargo clippy --workspace --all-targets -j 4 -- -D warnings`. Proves no warnings.
4. **Tests.** `cargo test --workspace -j 4`. Proves behaviour, error cases, fixtures, replay
   transports, the generated contract being current, and the fuzz tests at their short CI size.
5. **wasm rule.** `cargo build -p logica-core -p logica-protocols --target wasm32-unknown-unknown`.
   Proves the two crates still do no I/O.
6. **Firmware, if `firmware/` changed.** `cargo build -p logica-dla-firmware --profile firmware
   --target riscv32imac-unknown-none-elf`, then `node scripts/firmware-image.mjs
   target/riscv32imac-unknown-none-elf/firmware/logica-dla-firmware --limit 61440`; `cargo test -p
   logica-dla-firmware`. For the bootloader the target is `logica-dla-bootloader` with `--limit
   4096` (see `logica-firmware`).
7. **Gateware, if `gateware/` changed.** The design's `sim/check.sh` (for example `bash
   gateware/memory/sim/check.sh`, needs Icarus Verilog). Timing and hardware need `logica-gateware-build`
   and `logica-bench`.
8. **TypeScript, if `apps/`, `packages/` or the contract changed.** `npm run build`, `npm run lint`,
   `npm test`; for the window also `npm run test:e2e`.
9. **Repository rules.** `bash .github/scripts/test-checks.sh`; `bash .github/scripts/check-pr-title.sh
   "<title>"`; `bash .github/scripts/check-changelog.sh <base-sha> <head-sha> "<labels>"`.
10. **Docs.** The docs of the touched area say what the code does; `docs/progress.md` moved if a
    line moved; `CHANGELOG.md` has an entry or the PR has `no-changelog`; a driver or importer has
    its `PROVENANCE.md`.
11. **Hygiene.** No FNIRSI example captures, vendor binaries, dumps or secrets in the diff
    (`git diff --stat main..HEAD`).

Do not run `dla_check` (it switches PWM outputs on), anything that installs firmware, or anything
on a real device from here; those are `logica-bench` work and need the maintainer.

## On this Mac or on the build server

The maintainer's build server (`logica-gateware-build`) also runs commands in a container: a **run**.
Measured on 2027-01-02, three times each, in seconds; the Mac with `-j 2` while other agents worked:

| Check | Mac | Server, empty cache | Server, full cache |
| --- | --- | --- | --- |
| clippy, fresh worktree | 75 to 100 | 136 to 145 | 90 to 105; 8 cores: 53 to 58 |
| compiling the tests, fresh worktree | 236 to 262 | 440 to 466 | 267 to 322; 8 cores: 137 to 150 |
| running the tests | 292 to 330 | | 595 to 632; 8 cores: 521 to 532 |
| clippy and compiling the tests after an edit | 14 to 40 | | 8 cores: 242 to 263 |
| `npm run build`, fresh worktree | 110 to 141 | 202 to 223 | 36 to 37 |
| emulator; `packer` and `stream` simulation | 18 to 33; 36 to 58; 230 to 358 | 61 to 67 | 58 to 60; 144 to 150; 860 to 885 |

Server times are with 4 cores, the simulations with 1. So:

- **Stays on the Mac:** everything on USB, the macOS app, `cargo fmt`, every build and test after an
  edit, the firmware image, the emulator, the simulations, `npm run lint` and `npm test` alone.
- **Full Rust check (steps 3 to 5) before a push, from a fresh worktree:** on the server if 8 cores are
  free there, which is only while no FPGA build runs. It takes about 13 minutes instead of 11, and the
  Mac stays free. With 4 cores it takes 16 minutes or more: run it here. If `target` is already
  built, run it here too: about 6 minutes.
- **A change to the window that leaves Rust alone (step 8), from a fresh worktree:** on the server, as
  the engine comes from the cache. How long `npm run test:e2e` takes there is not measured yet.
- **CI on GitHub stays the judge.** A green run on the server replaces no check there, and is Linux
  only. Release builds are not made this way.

### How

1. `get_server_status` has to list the image `logica` in `run_images`. If it does not, everything stays
   on the Mac: `rust` and `node` have another compiler than `rust-toolchain.toml` pins, and lack
   programs that the tests start.
2. `list_builds` with `state: "active"`: with an FPGA build running or waiting, do not ask for 8 cores.
3. Pushed commit: `submit_run` with `git_ref`. Unpushed work: commit it, `git archive --format=tar.gz -o
   <file outside the repository> HEAD`, `create_upload_link` with `kind: "run"`, upload. Never pack
   the working folder: it can hold captures and vendor files.
4. Fields for the Rust check:
   ```
   project: "felix-homelab/logica"   run_image: "logica"   run_cpus: 8   run_prepare: ["cargo"]
   run_env: {"LOGICA_USB": "0", "TMPDIR": "/work/src/.tmp", "CARGO_BUILD_JOBS": "8"}
   run_commands: ["mkdir -p .tmp", "cargo fmt --all --check",
     "cargo clippy --workspace --all-targets -- -D warnings", "cargo test --workspace",
     "cargo build -p logica-core -p logica-protocols --target wasm32-unknown-unknown"]
   ```
   `TMPDIR`, because `/tmp` holds only 1 GB there and a ring capture in the tests needs more.
   `CARGO_BUILD_JOBS` always 8, also with fewer cores: the compiler cache counts it as part of
   the input, so another number finds nothing in it.
5. For the window: `run_cpus: 4`, `run_prepare: ["cargo", "npm", "electron"]`, in `run_env` also
   `"LOGICA_SMOKE_NO_SANDBOX": "1"` and `"LOGICA_COLD_START_LIMIT_MS": "3000"` as in CI, and the
   commands `mkdir -p .tmp`, `npm run build`, `npm run lint`, `npm test`,
   `xvfb-run -a npm run test:e2e`.
6. `wait_for_build`; on failure read `error` and `run_result` before the log. There is no `.git` folder in a
   run, so step 9 stays here. Report the run's number, and cancel only your own.

## Report

```
Verified by tests:   <each command, with pass or fail and the counts>
Verified by eye:     <what was read or looked at, not run>
Could not run:       <step and reason, for example "needs real hardware", "macOS only">
Findings:            <failures with file, line, the message and the likely cause>
```

Be plain. Never write "all green" for a step that was skipped.
