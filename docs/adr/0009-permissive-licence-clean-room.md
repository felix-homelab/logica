# ADR 0009: Apache-2.0 licence; drivers and importers written clean-room; firmware is our own code

Status: accepted; amended December 2026 (firmware and gateware)

## Context
The project is an open-source product. The open DLA drivers (libsigrok PR #311,
megabyte1024/libsigrok) and sigrok's protocol decoders are GPL; porting them would make the whole
project GPL. The maintainer wants a permissive licence for adoption and embeddability.

Since December 2026 the project also plans its own bootloader, MCU firmware and FPGA design for
the FNIRSI DLA, in this repository (ADR 0012). Writing those needs facts about the board that no
written description gives: which parts are on it, how they are wired, how the vendor firmware
starts them and talks to the FPGA.

## Decision
- Licence: **Apache-2.0** (full text in `LICENSE`): permissive, with an explicit patent grant.
- No code is ported from sigrok or any other GPL project, or from vendor software. Host drivers
  and third-party format importers are written clean-room under the "facts only" rule in
  [clean-room.md](../development/clean-room.md), each with a `PROVENANCE.md`. Nobody working on
  them, person or AI agent, opens GPL sources or vendor software source.
- Every dependency has a permissive licence compatible with Apache-2.0.
- sigrok's Python decoders are not run.
- **Firmware and gateware (amendment).** Everything committed in `firmware/` and `gateware/` is
  our own code under Apache-2.0. Reading out and studying the vendor firmware or FPGA bitstream
  **locally** is allowed as a source of facts. Dumps, disassembly and vendor binaries are never
  committed, attached to issues or pull requests, or redistributed, and the vendor firmware is
  never patched and shipped. Each firmware or gateware part has a `PROVENANCE.md` that records
  what was looked at and how.

The amendment is the maintainer's decision. **It has not had legal review.** It rests on the view
that facts about how a device works are not protected, while the vendor's code is; whether reading
a dump to learn those facts is permitted depends on the law where it is done and on any terms the
device was bought under. Contributors decide for themselves whether they may do it; nobody is
asked to.

## Consequences
- Driver work is slower: protocols come from written descriptions, our own USB captures and our
  own measurements.
- AI agents writing drivers follow the same rule (CLAUDE.md says so).
- The host driver rule did not change: the DLA driver's provenance still lists no vendor code,
  and stays that way. Facts first learned from a firmware dump may enter a host driver only as
  written facts in the device's documents, with their source named.
- If FX2 analysers are supported with the fx2lafw firmware, its binary would ship next to the app
  as an aggregate with its GPL-2.0-or-later notice and a source link; that is decided when the
  driver is built.
- If the legal view above proves wrong, the affected firmware parts have to be rewritten by
  someone who has not seen the dumps; the provenance notes are what makes that possible.
