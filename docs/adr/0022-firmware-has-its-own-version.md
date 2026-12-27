# ADR 0022: The DLA's firmware package has a version of its own

Status: accepted (December 2026). [ADR 0025](0025-dla-firmware-has-releases-of-its-own.md)
settles the tag's name, gives the package a changelog of its own, and lets the app's notice compare
version numbers.

## Context

The maintainer decided on 2026-12-23 that the first firmware release for the DLA is **Logica
0.1.0** (issue #240). ADR 0012 and RELEASING.md gave the MCU firmware the one version of the
product, so an analyser with our firmware says "Logica 0.2.0", the version of the app's source
when it was built. An analyser keeps what was installed on it while the app is updated many
times, and a release of the app says nothing about whether the analyser needs anything new.

## Decision

- **The DLA's firmware package has its own version**, following Semantic Versioning, in
  `firmware/application/Cargo.toml`. It names the MCU firmware and the capture design released
  with it: both carry the same number, 0.1.0 at the first release.
  `scripts/set-version.mjs` leaves it alone, as it does the bootloader's (ADR 0017).
- **It changes in the pull request that makes a release of the package**, not with every change
  to the source. An image is told apart by its size and CRC-32, not by this number.
- **The proposed tag is `dla-firmware-vX.Y.Z`**, beside `dla-bootloader-vX.Y.Z`; `v0.1.0` is
  the app's. There is no release workflow, tag check or tag ruleset for it yet: they come with
  the release, and settle the name.
- **The app does not ask whether a version is newer.** Analysers on the bench say 0.2.0 from
  before this record, and 0.1.0 has to be installable over them. An update is offered by
  comparing what the analyser holds with the package the app carries ("is it this one?"). An
  update today compares the image's bytes, and nothing in the app or the driver orders two
  firmware versions.
- **Changes stay in Logica's `CHANGELOG.md`** for now; whether the package gets a changelog of
  its own is decided with its release.

The other rule of ADR 0012 stands: the two ends of the USB protocol are one repository and are
changed together. That the host and the analyser may hold different versions is what the
capability bits of `0xD0` and the design's report are for.

## Consequences

- The window shows the app's version and, separately, "Logica 0.1.0" for the analyser.
  Every place that shows the second has to say whose it is.
- An analyser from the bench says 0.2.0, a higher number for an older image. Only the maintainer
  has such analysers.
