# ADR 0017: The DLA's bootloader has a version and a release of its own

Status: accepted (December 2026). Since [ADR 0025](0025-dla-firmware-has-releases-of-its-own.md)
the DLA's firmware package has releases of its own as well, not released with Logica as said below.

## Context

Logica has one version for everything, written in the files, and RELEASING.md said that firmware
and gateware would be released with the same version and tag as the host software. The first
thing of that kind to be released is the bootloader for the DLA's CH569 (`firmware/bootloader/`).
It does not fit that rule:

- **It changes rarely, and the app changes often.** With one version, every release of the app
  would bring a "new" bootloader whose image is the same bytes as the one before.
- **Replacing it is the one update that is not safe against a power cut** (ADR 0016): for a
  moment the analyser has no bootloader of ours. A new version number should mean that there is
  a reason to do that, not that the app was released.
- **What matters is what an analyser holds.** A bootloader stays on a device for years while the
  app on the computer is updated many times. Its version should name those bytes.
- The repository's "latest" release is what the app's update and the README's download link
  follow, so a bootloader release must not take that place.

The image that runs on the maintainer's DLA-32 Plus since 2026-12-09 (4,072 bytes, CRC-32
`709548a2`) builds from the source unchanged, so it can be released as it is.

## Decision

- **The bootloader has its own version**, following Semantic Versioning, in
  `firmware/bootloader/Cargo.toml`. `scripts/set-version.mjs` leaves it alone. The first is
  0.1.0. It changes in the pull request that changes the image, and only then.
- **Its tags are `dla-bootloader-vX.Y.Z`**, signed and made by the maintainer on a commit of
  `main`, immutable like every release tag. There are no pre-releases: an image is tried from a
  local build before it is tagged.
- **Its changelog is `firmware/bootloader/CHANGELOG.md`**; Logica's `CHANGELOG.md` stays the
  history of the app, the MCP server and the command line.
- **A tag builds a draft GitHub Release "DLA bootloader X.Y.Z"** (workflow `release-bootloader`)
  with the image `logica-dla-bootloader-X.Y.Z.bin`, `SHA256SUMS`, and notes that give its size
  and CRC-32 and begin with the warning in `firmware/bootloader/RELEASE-NOTICE.md`. It is never
  the repository's latest release.
- **The image does not carry its version.** 24 of its 4,096 bytes are left. The release notes
  give the image's length and CRC-32, and the bootloader's command `0xC3` answers the CRC-32 of
  a range of the code flash, so the bytes themselves say which release an analyser holds.
- **CI builds the image on every pull request** and fails when it does not fit 4,096 bytes.
- **Everything else keeps the one version.** The MCU firmware and the gateware are released
  with Logica, as planned, because they have to match the host software; the bootloader's
  commands have their own protocol version for that (`0xC0`).

Releasing the image changes nothing in ADR 0016: Logica does not install the bootloader on an
analyser that has FNIRSI's, and writes one only when the person asks for it in the app, to an
analyser that already waits in ours.

## Consequences

- There are two kinds of release in one repository, told apart by the tag's prefix and the
  release's title. Each release of Logica can say which bootloader versions it works with.
- A published image can be installed by anyone through the chip's factory bootloader, outside
  Logica. That erases FNIRSI's bootloader for good, and the bootloader ran on one device only.
  The release says so first, and points at what is not verified; it stays experimental.
- "Which bootloader is this" is answered by a checksum, not by a version reply. If the image
  ever has the room, a version byte can be added to the reply of `0xC0`.
- Nothing checks that a changed image comes with a changed version. The bootloader CI job prints
  the image's SHA-256, so a pull request shows whether the bytes changed.
- The tag ruleset and the required checks grow by one entry each (`.github/repo-settings.mjs`);
  the maintainer applies them.

## Note, 2026-12-31: no longer called experimental

By the maintainer's decision the release is no longer called experimental: it has run on one DLA-32 Plus without a failure so far.
What installing it erases, and what has not been verified, are still said first.
