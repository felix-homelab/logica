# Changelog

What changes for the people who use Logica, its MCP server or its command line. The format
follows [Keep a Changelog 1.1.0](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/spec/v2.0.0.html). How entries are written is in
[RELEASING.md](RELEASING.md#changelog).

## [Unreleased]

### Added

- **The DLA's four PWM outputs can be set with Logica's firmware,** between captures, with a capture
  design that has them. The device list shows the frequency and duty the output really has, an
  output counts as off only when the design says so, and they are switched off when the analyser is
  opened or closed and after an error. Tested against the fake firmware and design; no output has
  been switched on a device. (#PRNUM)


- **A stop of a capture with Logica's firmware is no longer lost while data comes in.** A block
  from the FPGA could overwrite the mark of the frame the firmware was sending, and the design
  then kept capturing, so the next capture's trigger was refused. The firmware sends such a
  frame again. Tested against a stand-in for the link; not tried on the analyser. (#282)
