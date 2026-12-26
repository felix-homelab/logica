# Clean-room rule for drivers, file formats, firmware and gateware

Logica has a permissive licence (ADR 0009). Code from GPL projects (libsigrok and its device
drivers, sigrok decoders, PulseView, DSView) and from vendor software (DLA_Logic, the
analyser's own firmware and bitstream) must not end up in it, not even translated into Rust or
into a hardware description language.

There are two rules: a strict one for everything that runs on the computer, and a wider one for
the firmware and FPGA work, where the strict one would leave nothing to work from.

## Host drivers and importers: facts only

| Allowed sources | Forbidden sources |
|---|---|
| Written protocol descriptions, for example `contrib/fnirsi-dla32.md` in libsigrok PR #311 and the PR discussion | Any source file of libsigrok, sigrok decoders, PulseView, DSView (`.c`, `.h`, `.cpp`, `.py`) |
| Forum posts and articles that describe behaviour | Code snippets quoted in forums or issues |
| Our own USB captures of any software talking to the device (Wireshark with USBPcap, usbmon, hooks that log what a program passes to its USB library) | Decompiled or disassembled vendor software (DLA_Logic) |
| Our own measurements of the device: send a setting, see what the captured data does | Source code of vendor software |
| Published format specifications (VCD, the sigrok `.sr` layout as documented on the sigrok wiki) | |
| Datasheets | |
| Facts written down in a device's `docs/` in this repository, with their source named | |

**WeAct Studio Logic Analyzer V2.** The maker's description of the protocol, `doc/protocol.md`
in its repository `WeActStudio.U3LogicAnalyzer`, is allowed, **that file only and without its
appendix on the firmware's source**. Its neighbours are not: the rest of that repository,
`doc/acquisition-sequence.md` included, is a GPL program or describes its inside. Fetch the file
by its own address; do not clone, browse or search the repository
(`devices/weact-la/docs/PROVENANCE.md`).

This applies to people **and** to AI agents. Agents working in this repository must not open, fetch
or search sigrok source files or vendor software, and must not write driver code "from memory" of
such code; they work from the allowed sources and from the transcripts in a device's `fixtures/`.

## Firmware and gateware

Everything committed in `firmware/` and `gateware/` is our own code under Apache-2.0, written new.

For this work, and only for it, one more source of facts is allowed: **reading out the vendor
firmware or FPGA bitstream from a device one owns and studying it locally.** What that means:

| Allowed | Never |
|---|---|
| Reading the flash or the configuration memory of your own device, and looking at the dump on your own machine to learn facts: which parts are on the board, how they are wired, register values, the order in which the hardware is started, how the MCU and the FPGA talk | Committing a dump, a part of one, disassembly, decompiled output, or any vendor binary or installer |
| Writing those facts down in your own words in the device's `docs/` (for example `devices/fnirsi-dla/docs/hardware.md`), each with how it was found | Pasting dumps or disassembly into issues, pull requests, commit messages, chats or CI logs |
| Datasheets, the board itself (part markings, tracing connections), measurements | Shipping, patching or redistributing the vendor firmware or bitstream |
| | Translating vendor code line by line into our code |

- A `PROVENANCE.md` in each firmware or gateware part records what was looked at (which device,
  which firmware version, which memory), how (which tool, which interface), by whom and when, and
  which facts came from it.
- Dumps stay on the machine of the person who made them, outside the repository's folder or in a
  git-ignored place.
- AI agents do not read out or study vendor firmware on their own initiative. If the maintainer
  does it, the agent works from the facts the maintainer wrote down.
- A fact first learned from a dump may be used by a host driver only once it is a written fact in
  the device's documents, with its source named. The host driver's own provenance note then says
  so.

**This rule is the maintainer's decision and has not had legal review.** It rests on the view that
facts about how a device works are not protected, while the vendor's code is. Whether reading out
and studying firmware is permitted depends on the law where you are and on the terms you bought
the device under. Nobody is asked to do it; if you are unsure whether you may, do not, and work
from the written facts instead.

## Provenance note

Every driver, every importer for a third-party format, and every firmware or gateware part has a
`PROVENANCE.md` (for a device, in its `docs/`; for an importer, next to its code): which allowed
sources were used (with links or transcript names), who wrote it, and what is still unverified. A
review checks that the note exists and lists only allowed sources.

## If someone has read forbidden code

Someone who has read GPL driver code or decompiled vendor software for a device does not write or
review the host driver for it. Say so in the pull request; another contributor takes it. Someone
who has studied a vendor firmware dump under the rule above may write firmware and gateware, and
may write the facts down; whether they should also write host driver code from those facts is
judged case by case and recorded in the provenance note.

## Vendor example files

FNIRSI's example captures (`I2C.demo`, `SPI.demo`, `UART.demo`, shipped with DLA_Logic) are not
ours to publish. They are local-only fixtures and are never committed
([testing.md](testing.md#fixtures)).
