# ADR 0019: Our DLA firmware and FPGA design are installed as one package that comes with the app

Status: accepted 2026-12-24, with [the maintainer's answers](#the-maintainers-answers). Parts of
it are built and others are not; [what is built](#what-is-built) says which. The design and the
slices it is built in are in [#240](https://github.com/felix-homelab/logica/issues/240).

**[ADR 0025](0025-dla-firmware-has-releases-of-its-own.md) replaces parts of this record** (2026-12-27): the package does
not come with the app, Logica downloads it when the person asks and checks a signature, and a tested
draft is published as it is, without a record of an approved candidate. What is built still follows
the text below.

## Context

The goal of the first firmware release is every feature of the stock firmware (Buffer mode and
the DLA-16 Plus left out for now), and more stable. So plugging the analyser in has to be enough.
When this record was proposed it was not:

- The FPGA reads its image from the flash U38 by itself, in about 1.9 s, once the MCU gives it
  supply. U38 holds FNIRSI's design. Our designs are loaded over USB from the bench (`0xD7`) and
  are gone when the analyser is unplugged.
- Our firmware started on USB 2 and moved to USB 3 only when told to (`0xD9`). It went back when
  the link was lost or no command came within 10 s.
- The app writes FNIRSI's package or a bootloader image of ours (ADR 0016). An analyser that runs
  our firmware is not offered an update.
- ADR 0012 and 0017 say that the firmware and gateware are released with Logica, not how
  ([ADR 0022](0022-firmware-has-its-own-version.md) has since given them a version of their own).
  CI builds the firmware and keeps nothing. It cannot build the bitstream itself, which needs
  Pango's suite, but it can ask the maintainer's build server to.
- **Writing U38 through our bootloader is coded and simulated, and has never run on a device.**
  Neither have the bootloader's watchdog or an update that is cut off.

Reading the code also showed four faults that any way of doing this has to fix (all four are
fixed in the code since, and not all of it has run on a device; see
[what is built](#what-is-built)):

1. A new commit record keeps the flags of the one in force. Once our firmware is committed with
   "start the watchdog", FNIRSI's put back would keep it. Whether FNIRSI's application feeds the
   watchdog is not known; if it does not, it is reset at every start.
2. An update commits a new application while the record still says "FPGA image whole" and only
   then writes U38. A cut in between starts a mismatched pair.
3. A load over USB leaves the flash U38 asleep. The firmware wakes it when it starts and before it
   gives the FPGA supply, but not on the way into the bootloader, and the bootloader does not wake
   it. By the code, writing U38 then fails until the firmware has started again or the analyser
   was unplugged.
4. Our firmware runs without the watchdog, because FNIRSI's record did not ask for it and the flag
   is kept. A firmware that hangs at every start then needs the case open.

## Decision

**Start and design**

- **The FPGA loads our design from U38, at address 0, by itself.** The MCU and the FPGA do not
  depend on each other to start, so an analyser with a useless design still reaches the
  bootloader over USB. The firmware asks the design what it is; when it is silent the firmware
  switches the FPGA's supply off and on once, then says so. It does not sum U38 at every start:
  that costs start time, and the design's answer says more.
- **One bitstream for every mode.** It is quiet after configuration (test outputs off, nothing
  sent before the MCU allows it), answers the describe frame at most 2.5 s after its supply comes
  on, also when the DDR3 did not calibrate, and reports its name, version and an **interface
  number** that changes when an older firmware or host could not use the design.
- **Loading over USB stays a bench tool** and is how the exact image is tried before it is first
  written to the flash.

**USB 3**

- **The firmware chooses USB 3 by itself** at start, without waiting for the FPGA or the app. With
  no USB 3 host it falls back to USB 2 and says why. "Enumerated" keeps it on the link, not a
  command, since Logica may not be running at power-on. A lost link is tried again on USB 3 first.
  When a host is there but cannot enumerate it on either link, it restarts into the bootloader,
  which has a USB 2 stack of its own. `usb3 leave` is kept for the bench. The times are set on the
  device.
- **A capture that loses its link ends** with that reason and what had arrived; it is not resumed.

**The package and the update**

- **One file holds the MCU application and the FPGA image**, `logica-dla32-X.Y.Z.fw`, with one
  reader and one writer in `devices/fnirsi-dla/protocol`. It names the model, the firmware
  package's own version ([ADR 0022](0022-firmware-has-its-own-version.md): not Logica's, 0.1.0 at
  the first release, the same for the firmware and the design; it is also the `X.Y.Z` of the file
  name),
  the lowest bootloader protocol and the interface number, and has a CRC-32 over each image and
  over the whole. Unknown optional fields are skipped, unknown required ones refused. The
  bootloader is never in it (ADR 0017).
- **Compatibility:** the model must match (an analyser in the bootloader can be asked without a
  new bootloader, because `0xC3` answers the CRC-32 of the 4-byte word that holds the model, and
  that can be reversed); firmware and design need the same interface number; app and firmware need
  the same protocol version, with anything newer behind capability bits. A downgrade is allowed
  and said.
- **One order of writing, with one commit at the end.** Compare both images and the model; if U38
  differs, commit the present application with "FPGA image whole" cleared; write and check U38;
  write and check the application; commit the new application with "whole" and the flags of its
  kind; restart. After a cut at any step the old pair starts, the new pair starts, or the
  bootloader waits and the update is run again. FNIRSI's package goes the same way.
- **The watchdog is on for every firmware of ours from a package, and for no other**: the flags
  follow the kind of application, not the last record.
- **The package comes with the app**, and "Choose a file…" stays for FNIRSI's file or another
  package. The app offers an update and never starts one; it is urgent only when the analyser
  cannot capture without it. Everything of ADR 0016 about who may write stays: the person, the
  lease, the dialog, our bootloader only.
- **The package carries no signature, and the app says so.** The CRC finds damage, not forgery.
  The bootloader checks no signature, and the installers are unsigned, so a signature checked by
  the app would rest on nothing stronger than the app.
- **Installing the bootloader stays outside Logica** (ADR 0016). What an installation costs is said
  on the page that explains it, in the bootloader's release notes and in "About this analyser":
  FNIRSI's bootloader is erased for good and its updater stops working, the case has to be opened
  and the chip's settings (64 KB + 64 KB, download pin PA13) be right, on how many analysers it
  has been tried, and that it is for the DLA-32 Plus only. Before ours first replaces FNIRSI's,
  the dialog says what is missing and names FNIRSI's firmware file as the way back.

**The release**

Our own bitstream may be published (the maintainer's decision, 2026-12-23). It is not committed:
the maintainer's build server builds it from source when CI asks, and it ships as a release file.

- **Only two things reach the server**: a release candidate tag `vX.Y.Z-rc.N` whose release file
  asks for a candidate, and a manual run on `main`, which publishes nothing. Each needs the
  maintainer's approval. Pull requests, pushes and schedules never do. The token and address are
  secrets of a GitHub environment that admits only `main` and candidate tags, the job checks that
  the commit is on `main` or a release branch, and no workflow uses `pull_request_target` or
  `workflow_run`.
- **A gate** pinned in a committed file checks the commit, the suite's version, the seed, the
  timing report with every expected clock, the critical messages, the file's length and hash,
  and the design's interface number. The job fails otherwise.
- **The candidate's workflow** builds the firmware, takes the bitstream from the server, makes
  one package, bundles it with the installers and uploads it with both images and a manifest to
  a draft release. **The bench tests those files** before the draft is published.
- **The final release publishes the tested file unchanged.** A committed text file,
  `firmware/release/dla32.json`, names the approved candidate and the SHA-256 of the package,
  firmware and bitstream, so the signed tag covers the exact bytes without their being in git.
  The final tag downloads the package, compares it, checks its attestation and builds neither
  image. It does not need the server.
- **Proof:** `SHA256SUMS`, the manifest, the committed hashes and a GitHub build attestation. The
  attestation shows that this repository's workflow published these bytes from that commit, and
  so what CI received and packed. **It does not show that the server built the bitstream
  honestly**; only a rebuild does, which needs Pango's licence, and the release notes say so.
- The package names its own version without `-rc.N` and holds no time. ADR 0022 proposes a tag
  `dla-firmware-vX.Y.Z` for the package; there is no release workflow for it, and the first
  release of the package settles the name. Nothing above waits for it.
- **The first release is public and experimental**, for owners of a DLA-32 Plus, and says so
  where it is offered: the case has to be opened, FNIRSI's bootloader is erased for good, and it
  was tested on one analyser only.
- **The firmware keeps WCH's USB ID `1a86:5537`**, the one the analyser has today.
- **Capture is on USB 3 only** in the first release; on USB 2 Logica says clearly that it cannot
  capture there. Capture on USB 2 may come later.

**The first write of U38** is made in steps, each by the maintainer or after a yes to that step
(accepting this record is not that yes), and stops at the first unexpected result: read and compare what is there; try the firmware and the
watchdog with U38 untouched; try the release candidate's own bitstream over USB; after a replug write one erased
sector at the far end of U38; write FNIRSI's own image over itself and start it; only then write
ours, go back to FNIRSI's, and cut the power during updates. The commands, and what has to be seen
at each step, are in
[first-flash-write.md](../../devices/fnirsi-dla/docs/first-flash-write.md).

## Rejected

| Option | Why not |
|---|---|
| The app loads the design over USB at every plug-in | Needs the app, on USB 2, then a move to USB 3; no capture from power-on |
| Two images in U38 (Pango's multi-boot) | More states to test and the tool's support has not been looked at; a cut-off write is already caught by the waiting bootloader |
| The app moves the analyser to USB 3 (today's `0xD9`) | A second enumeration at every start, and every other host stays on USB 2 |
| Downloading the package from the release | A new way for a wrong file to get in, needs a network, and can fetch a version that does not fit the app |
| The bitstream committed to the repository | It may be published, but is not to be committed (the maintainer's decision): it is built from source and ships as a release file, and git does not grow with every design version |
| A self-hosted runner beside the build server | A runner to keep running and clean, and code from a pull request may run on the maintainer's machine |
| The maintainer uploads the bitstream to the draft release | Manual work at every release, and the wrong file can be uploaded |
| Building again for the final tag | The released file would not be the tested one, and every final release would need the server |
| A signature checked by the app | See above |

## Consequences

- This changes two statements of ADR 0016: the file is no longer only FNIRSI's, and an analyser in
  our bootloader can be asked its model.
- The command API, MCP, the CLI and `.lacap` do not change; what the firmware newly reports is
  behind capability bits. No new bootloader is needed, so the one update that is not safe against
  a power cut is never needed here.
- A new candidate needs the build server; a final release does not. When the server is off or the
  build fails, the draft stays incomplete and is not published.
- A token for the build server is kept at GitHub. Whoever got it could start builds under its
  account until it is revoked; an account of its own, an expiry date and the approval limit that.
- What an attestation does not show about the bitstream stays unproven until somebody rebuilds it.
- The way back is to run the update again with the case closed. FNIRSI's application can be put
  back from FNIRSI's file; its FPGA design only by the same U38 write that has not run yet; its
  bootloader never.
- The bootloader does not see U38 going bad later. The firmware then finds the design silent and
  the app says to update the firmware.
- If U38 cannot be written on a device, the decision to start from U38 falls; the MCU and the way
  back to FNIRSI's application are not affected, and loading from the bench still works.
- `firmware.update` holds the engine while it writes (ADR 0016). If writing U38 proves long on the
  device, that is decided again.
- Our firmware cannot capture on USB 2 (in the first release).
- All of this rests on one analyser. Nothing was tried on a second one.

## What is built

As of 2026-12-24. "On a device" means the maintainer's DLA-32 Plus.

| Part | State |
|---|---|
| One order of writing, flags by the kind of application (faults 1 and 2) | Built; tested against the simulated flash with a stop at every step. Writing U38 has not run on a device |
| The model of an analyser in the bootloader | Built; the word was read on a device on 2026-12-24 (`00 fa 00 00`, DLA-32 Plus) |
| USB 3 by itself at start, falling back, the way out, and USB 3 again after a computer slept; the flash woken before every restart (fault 3) | Built and tested on the computer; not run on a device |
| The design's state in the describe reply, one reload of a silent design, why it is on USB 2 | Built and tested on the computer; not run on a device |
| The watchdog (fault 4) | The bootloader starts it when the record asks and the firmware feeds it; neither has been tried on a device, and the firmware installed there has it off |
| Bench tools and the steps for the first write of U38 | Ready. Parts of steps 1, 2 and 4 ran on 2026-12-24, none is completed, and U38 has never been written |
| The package and updating from it | Built; the update is tested against the simulated flash, to ours, between ours and back to FNIRSI's. Not run on a device |
| The app carrying and offering the package | Built; tested with a pretend analyser. No build carries a package, so nothing is offered yet; that waits for the first write of U38 on a device |
| An analyser with our firmware can be updated, and says when it needs it | Built; tested on the computer, not run on a device |
| The script that asks the build server, its gate, and the check that an approved package is unchanged | Built (`scripts/gateware-build.mjs`, `scripts/dla-package.mjs`); tested against a made-up server, not run against the real one |
| The release workflow that runs them | Built (2026-12-27, `.github/workflows/release.yml`); has not run with a package, and needs the GitHub environment `dla-build` first |

## The maintainer's answers

The numbers are those of #240.

1. *2026-12-24:* capture on USB 3 only is acceptable for the first release, with a clear sentence
   on USB 2. Capture on USB 2 may come later, and needs a design of its own.
2. *2026-12-23:* the bitstream may be published and is not committed
   ([the release](#decision)).
3. *2026-12-24:* a release keeps WCH's USB ID `1a86:5537`. Changing it later also means replacing
   the bootloader, which is not safe against a power cut. *2026-12-25:* an ID of our own after all,
   for the firmware first, once pid.codes has accepted it; names already now
   ([ADR 0023](0023-usb-names-of-our-own.md)).
4. *2026-12-24:* the first release is public and experimental, for DLA-32 Plus owners, with clear
   warnings: the case has to be opened, FNIRSI's bootloader is erased for good, and it was tested
   on one analyser only.

The plan as a whole was accepted on 2026-12-24: firmware and FPGA design ship as one package
inside the app, and the app writes both after the person confirms. The first real write of U38
still needs a yes of its own.

*2026-12-26:* a release may carry an already approved package, under its old version, when it is
unchanged, and the release checks that it is. Any change to it needs a new approval
([RELEASING.md](../../RELEASING.md#carrying-an-approved-package) says what is compared).

## Note, 2026-12-31: no longer called experimental

By the maintainer's decision the releases are no longer called experimental, and the DLA-16 Plus is supported too. What was tried on
which model is still said.
