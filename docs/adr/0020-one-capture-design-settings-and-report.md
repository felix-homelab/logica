# ADR 0020: One capture design, its settings and its report

Status: accepted (the report, the status words and the settings frames are defined, and the fast
design sends the status and checks the frames; its release build has the trigger, the outputs and
the light; the threshold and the driver's side follow in issue #241)

## Context

The DLA has two capture designs with different features, and a setting a design does not take is
silent: a capture runs with whatever was set before, or with nothing (#208, #241). The first
release is to have every stream feature of the stock analyser, and be more dependable.

## Decision

- **`gateware/fast` is the only release design**, with the packer and every block through the
  DDR3.
- **The design's report is the single source of what the driver offers**: widths and rates, the
  trigger, the threshold's calibration, the outputs. What a design does not report it does not
  have. The limits of the first release (the stock's stream values) are a report, not code.
- **Settings frames carry a version and a nonce.** The design adds status words after its
  report's checksum with the nonces it has in force, and the driver compares them before it
  captures. Adding a tag, a frame or a word does not raise the settings version; changing the
  meaning of one does.
- **The trigger looks at the kept samples of all 32 inputs** and goes back after each level.
- **The outputs are independent of captures** and off by default (safety class `output`).

## Alternatives

- Plain blocks in the release: smaller, but no reserve on a busy computer.
- The rate limit in the driver: the driver would have to tell a release from a bench build, and
  lifting the limit would be in two places.
- One bitstream per mode, a calibration table in the driver, or a new block format with the
  trigger's place inside a block.

## Consequences

- A new feature needs a tag. A host older than a design skips what it does not know; a design
  older than a host is offered what it has, so host, firmware and design can be updated in any
  order.
- `gateware/inputs` is retired once `fast` has its features.
- The report and its status words share one frame of 64 words.
