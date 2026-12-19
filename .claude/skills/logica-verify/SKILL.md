---
name: logica-verify
description: Run the full Logica definition of done on a branch or on main and report what was verified. Use for "verify", "is it done", "run all checks", "check the branch".
---

# Definition of done, in order

Run from the repository root, with `-j 4`. Stop at the first red step and report it; fixing is a
separate job. Skip a step only if the change cannot touch it, and say so.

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

## Report

```
Verified by tests:   <each command, with pass or fail and the counts>
Verified by eye:     <what was read or looked at, not run>
Could not run:       <step and reason, for example "needs real hardware", "macOS only">
Findings:            <failures with file, line, the message and the likely cause>
```

Be plain. Never write "all green" for a step that was skipped.
