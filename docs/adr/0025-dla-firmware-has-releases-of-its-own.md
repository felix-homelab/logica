# ADR 0025: The DLA's firmware has releases of its own, and Logica says when there is a newer one

Status: accepted (December 2026), with [the maintainer's answers](#the-maintainers-answers); nothing
of it is built yet. The design, the pull requests and the tests are in
[#436](https://github.com/felix-homelab/logica/issues/436), those for the bootloader in
[#439](https://github.com/felix-homelab/logica/issues/439).

## Context

ADR 0019 let a release of Logica carry the DLA firmware package, the MCU firmware and the FPGA
design in one file. Every new firmware or gateware then needs a new Logica, also when nothing in
Logica changed. The maintainer decided on 2026-12-27 that Logica does not carry it. Logica says when
GitHub has a newer version of Logica, of the DLA's bootloader or of its firmware package, and can
download the package.

An installed Logica therefore has to judge releases that did not exist when it was built.

## Decision

**Releases**

- **The package is released under its own tag, `dla-firmware-vX.Y.Z`**, signed, on a commit of
  `main`, by a workflow of its own. It is never the repository's latest release, which Logica's
  own update follows. Its changelog is `firmware/application/CHANGELOG.md`.
- **The draft that was tested is what is published.** There is no promotion of a candidate and no
  committed record of an approved package. A draft that fails its tests is not published, and its
  number is not used again. `-rc.N` is possible, as a pre-release, when other people should test.
- **Tests count for an image by its SHA-256.** When both images of a build equal the tested ones,
  and the bootloader is the same, a short recheck from the draft is enough. Otherwise all tests run
  again.
- **Each release has a description**, `logica-dla32-X.Y.Z.json`, with a `schema` number: model,
  the Logica and bootloader versions it needs, size and SHA-256 of the package, what is new.
- **The maintainer signs the description** with the SSH key that signs the tags
  (`ssh-keygen -Y sign`, namespace `logica-dla-firmware`), after the tests and after checking the
  build attestation. The signature is the approval.

**Logica**

- **The check is in the main process**, beside Logica's own update check, not in the engine: it is
  upkeep of the app, and the engine has no HTTP client. It reads the public list of releases at most
  once a day by itself, or when the person asks. The setting "Check for updates" switches it off. It
  sends nothing about the person or the analyser.
- **It tells releases apart by their tags** and ignores drafts, pre-releases and tags of any other
  form.
- **A package is downloaded when the person asks**, and used only when the signature, the tag, the
  size and the SHA-256 are right. A description that asks for a newer Logica, or has a `schema` this
  one does not know, leads to "Update Logica first".
- **Installing is unchanged** (ADR 0016): the dialog shows the plan, the person confirms each time,
  and MCP cannot do it. "Choose a file…" stays, and checks no signature.

**The bootloader**

- **Logica also installs a newer bootloader of ours over an older one of ours**, once the tests of
  #439 have passed on a device. Until then it only says that there is one, with a link. An analyser
  with FNIRSI's bootloader still gets ours only with the case open, outside Logica.
- **A warning screen of its own comes before anything is written**, apart from the firmware update
  and never one click with it. This holds however safe the way becomes:
  - it says what can happen when the power or the cable goes, what the way back needs, how long it
    takes and what to do meanwhile, and no more danger than there is;
  - the person ticks that they understand, then presses a button that names the action. The box
    starts empty each time, Cancel is the default, and Enter does not confirm;
  - Logica refuses while it sees a reason: a capture runs, the battery is low without a power
    supply, the model or the bootloader is not known, or the image has no valid signature.
- **Never through MCP and never by an assistant**, as for all firmware (ADR 0016).
- **Today's bootloader cannot be replaced without a dangerous moment**: there is one, and its
  sector is erased first. #439 proposes a small part that is never replaced and a part that is.
  That layout is a decision of its own.
- A running analyser does not say which bootloader it has. It is known in the bootloader, by
  checksum, and later from a firmware that answers for it.

## What this changes

| Record | Change |
|---|---|
| 0016 | A firmware file can also be one that Logica downloaded. A bootloader has a warning screen of its own, and its image needs a signature |
| 0017 | The bootloader is no longer the only part with releases of its own. Its releases get a signed description too |
| 0019 | The package does not come with the app; downloading it and checking a signature, both rejected there, are decided here. The build server, its gate and its approval stay |
| 0022 | The tag's name is settled, and the package has its own changelog. A notice compares version numbers; an analyser with a higher number gets none, and the dialog still offers the release |

## Rejected

| Option | Why not |
|---|---|
| Logica carries the package | Every firmware needs a new Logica |
| A check in the engine | An HTTP client and TLS as new dependencies, for something agents have no use for |
| An index file on `main` | A pull request more per release, and it can disagree with the releases |
| Only a SHA-256 in the release | Shows a broken download, not a swapped file |
| Checking GitHub's attestation in the app | A Sigstore library and its trust roots in the app; the maintainer checks it before signing instead |
| Only a link for a newer bootloader | Recommended first; the maintainer decided that Logica installs it, with the warning |
| The bootloader together with the firmware in one step | The person would confirm the greater risk without seeing it |

## Consequences

- Firmware and gateware can be released without a release of Logica. Logica 0.3.0 can install such a
  package through "Choose a file…", without a notice.
- Each firmware release costs the maintainer a signed tag, an approval, a signature and the
  publishing.
- **The signature protects the package, not Logica.** Logica's own updates are not signed, so
  whoever takes over the repository could ship a changed Logica.
- A lost key needs a release of Logica with a new public key.
- The description is a format that installed copies read. Fields may be added; anything else needs a
  new `schema`, which older copies answer with "Update Logica first".
- Marking a release as a pre-release withdraws it from every app at its next check.
- The list holds the newest 100 releases. A firmware release older than that is no longer found.

## Note, 2026-12-29: one release for both models

A firmware release holds the files for the DLA-32 Plus and the DLA-16 Plus, as the maintainer asked
(#454). Nothing had been published before, so the first description has this form:

- One tag, version, changelog, description and signature. The description is `logica-dla-X.Y.Z.json`
  instead of `logica-dla32-X.Y.Z.json`. It has the firmware, which is the same for both, and a list
  `models` with the package, the FPGA image and the needed versions of each.
- `experimental` and `ran_on_this_model` say in the description that our firmware has never run on a
  DLA-16 Plus. The files' names and the package say it too.
- Logica does not tell owners of a DLA-16 Plus about new firmware by itself while that is so.

## Note, 2026-12-31: no extra hurdle for the DLA-16 Plus

The maintainer decided that the DLA-16 Plus's package is installed like the DLA-32 Plus's (#454).

- From 0.1.1 the files' names, the description and the release notice do not call the DLA-16
  Plus's files experimental beyond what holds for both models. `experimental` stays in the
  description and is `false` for every model, so the `schema` does not change.
- What was tried is still said: `ran_on_this_model: false`, the release notice and Logica's install
  dialog.
- Logica no longer asks for a tick of its own, also for the published 0.1.0.
- The package keeps its "never ran" mark. Logica 0.3.0 and 0.3.1 refuse a package that has it
  and would install one without it without saying anything. 0.4.0 asks for its tick with or
  without it.
- Logica still does not tell owners of a DLA-16 Plus about new firmware by itself.
- The DLA-16 Plus is supported, and neither the firmware nor the bootloader is called experimental
  any more, for either model. What cannot be undone and what was tried are said as before.

## Note, 2026-12-31: owners of a DLA-16 Plus are told too

The maintainer decided, when the check for newer firmware was scheduled, that Logica tells owners
of both models. This replaces the last point of the two notes above about the DLA-16 Plus, and
what ADR 0016 said of it.

## Note, 2026-12-31: what is built

The releases are built, with their workflow and signed description; DLA firmware 0.1.0 is the
first. Logica's check for newer firmware is built: it takes only a signed release and says when
there is one, and downloads it and offers to install it when the person asks
([#436](https://github.com/felix-homelab/logica/issues/436)). The app carries no package any more.
The same
request tells of a newer Logica where the app does not update itself. Not built: everything about a newer bootloader
([#439](https://github.com/felix-homelab/logica/issues/439)).

## The maintainer's answers

All of 2026-12-27.

1. Logica does not carry the package. It says when GitHub has a newer version, and may download it.
2. Each firmware release is signed with the key that signs the tags.
3. The tested draft is what is published; one that fails costs its number.
4. Logica installs a newer bootloader too, with a big warning that has to be confirmed.
