# Provenance: fast

Rule: [docs/development/clean-room.md](../../docs/development/clean-room.md#firmware-and-gateware).
Everything here is our own design under Apache-2.0, written new.

## What was looked at

Written on 2026-12-19 by an AI agent (Claude) at the maintainer's request (issue #208, its first
gateware step). No vendor bitstream, dump or disassembly was read, no library file of the suite
was opened, and no source file of another project was opened to write it.

- **Our own designs**: the stream core (`gateware/stream/rtl/stream_core.v`, given the `WORDS`
  mode here), its sampling clock, the inputs design's pins and threshold (`gateware/inputs`), the
  memory's clock start and PHY (`gateware/memory/rtl/memory_clocks.v`, `ddr3_phy.v`), whose way
  of starting the I/O clocks is followed, and the packer's CRC function (`gateware/packer`).
- **The facts already recorded** in [gateware/memory/PROVENANCE.md](../memory/PROVENANCE.md) and
  [gateware/stream/PROVENANCE.md](../stream/PROVENANCE.md): the names, ports and parameters of
  `GTP_PLL_E1`, `GTP_CLKBUFG`, `GTP_IOCLKBUF`, `GTP_IOCLKDIV`, `GTP_IODELAY` and `GTP_ISERDES`,
  that `IDES8` takes its input on both edges of `DESCLK` with the first bit at `DO[0]`, and that
  an I/O clock buffer drives the I/O of its own region. No other primitive is used.
- **Issue #208**: the maintainer's decisions, the inputs' banks (from
  [fpga-design.md](../../devices/fnirsi-dla/docs/fpga-design.md)) and the facts of the timing
  probes 102 to 104 (500 MHz from one PLL to both banks through two I/O clock buffers, a word
  clock divided in the I/O, the probes' failing reset path).
- **The layout** of the packed stream and of the start's lane map
  ([packed-stream.md](../../devices/fnirsi-dla/docs/packed-stream.md)), and `fpga::LaneMap` in
  `devices/fnirsi-dla/protocol`, whose words the testbench's map was checked against.

The FIFO, the lanes, the blocks, the simulation stand-ins (`sim/fast_models.v`, written from the
facts above, not from the suite's models) and the testbench are ours.

## Builds

On the maintainer's build server, Pango Design Suite 2024.2-SP2, from a local archive (SHA-256
`f85f3172c5b32378856e441b8570a52ac8888ea39d0def9fdfe06bbe2942da67`): builds 105 (`fast_top`)
and 106 (`fast_pattern_top`), simulations 107 and 108. The bitstreams stay out of the
repository (README.md, "Building it", has their hashes).

On 2026-12-20 the same agent added the drops of whole blocks, the builds with the memory and the
probe word, from the same sources and the memory's own core (`gateware/memory/rtl/memory_buffer.v`,
`ddr3_fifo.v`, `sim/ddr3_model.v`, `constraints` of `gateware/inputs`' memory build), nothing
else. Archive SHA-256 `cb5d1dc2f3a07d6a2de493af211e00d868d3baa6243c2e11774db1c0da7622d8`:
simulation 113, builds 114 to 117, whose bitstreams also stay out of the repository.

Later on 2026-12-20 the same agent put the packer into the builds with the memory
(`rtl/block_fifo.v`, `rtl/block_pass.v`, `PACKED` in `rtl/fast_design.v`, the pattern's period in
`rtl/fast_divide.v`, word 9 of the start in `gateware/stream/rtl/stream_core.v`) from our own
packer (`gateware/packer/rtl/word_packer.v`) and layout, nothing else. Archive SHA-256
`4950989c533b7ae242db333f276badd032bc0465446acef4c8bf7d4eedfc91a1`: builds 135 and 136, whose
bitstreams stay out of the repository.

On 2026-12-23 the same agent made one divider of the modes' six (`rtl/fast_divide.v`,
`rtl/fast_modes.v`, #241) from our own sources, nothing else. Archive SHA-256
`3ac841b930555059f5ed576e5dd62784faac717b3ca957fd62f5a346920c2c9b`: builds 141 to 144, whose
bitstreams stay out of the repository.

Later on 2026-12-23 the same agent added the first release's build (`rtl/fast_release_top.v`,
`rtl/fast_release_pattern_top.v`, `rtl/fast_release_report.v`, `sim/check_release.sh`, #241) from
our own sources and the stock's rate table in `devices/fnirsi-dla/docs/PROTOCOL.md`, nothing else.
Archive SHA-256 `c1b011358d31cf0ccc0c4dd9c45c4dfeb68ce72f8d3ac0115db87fba6b9b2787`: builds 165 and
166, whose bitstreams stay out of the repository.

Later on 2026-12-23 the same agent added the settings frames and the status words
(`rtl/fast_settings.v`, `sim/settings_tb.v`, `sim/check_settings.sh`, `FRAMES` in
`gateware/stream/rtl/stream_core.v`, #241) from our own sources, the layout in
`devices/fnirsi-dla/docs/packed-stream.md` and its readers in `devices/fnirsi-dla/protocol`, nothing
else. Archive SHA-256 `8df5a699b2c085507b5ee82013481fa055f706756355bacd0574ed460eac0e87`: builds
194 and 195, whose bitstreams stay out of the repository.

Later on 2026-12-23 the same agent wrote the trigger (`rtl/fast_trigger.v`, `sim/trigger_tb.v`,
`sim/check_trigger.sh`, `fit/`, #241) from the plan in #241 and the protocol crate's reference
(`trigger::Trigger`), nothing else. Archive SHA-256
`0fe971126fde54bb2ae896e5b54fd34321c5c69cb044f9d6d3f0d47cdc3963bc`: build 203, which makes no
bitstream.

Later on 2026-12-23 the same agent put the trigger into the release's builds (`rtl/trigger_gate.v`,
`sim/gate_tb.v`, `sim/check_gate.sh`, #241) from the plan in #241 and our own sources, nothing else.
Archive SHA-256 `ceba9aaa1fa37b59751859b90da0f1dfad467be53050496a38f3d3598129229a`: builds 227 and
228, whose bitstreams stay out of the repository.

Later on 2026-12-23 the same agent wrote the signal outputs (`rtl/fast_outputs.v`,
`sim/outputs_tb.v`, `sim/check_outputs.sh`, the outputs' files in `fit/`, #241) from the plan in
#241, the outputs frame in `devices/fnirsi-dla/docs/packed-stream.md`, the pins in
`devices/fnirsi-dla/docs/pinout.md` and the output cell as `gateware/stream/rtl/stream_core.v` uses
it, nothing else. Archive SHA-256
`a8bb28cd6b9b1b903b914ca73d8e7f498cae0909bf0bc791df6ae87af9818c71`: build 231, which makes no
bitstream.

Later on 2026-12-23 the same agent wrote the light (`rtl/fast_light.v`, `sim/light_tb.v`,
`sim/check_light.sh`, #241) from the table in #241, the light frame in
`devices/fnirsi-dla/docs/packed-stream.md` and the light in `gateware/stream/rtl/stream_core.v`,
nothing else. Archive SHA-256
`cdb40bec5f0999068f8d220a87497e523aeda4a24f56ce5636904b33049c887c`: build 235, which makes no
bitstream.

Later on 2026-12-23 the same agent put the outputs into the release's builds (`TAKES[1]` in
`rtl/fast_design.v`, #241) from the plan in #241 and our own sources, nothing else. Archive SHA-256
`c999ff640c3f7fe3555bc0696b874a2b682c1427a9bddc4eded710691a53d54a`: builds 236 and 237, whose
bitstreams stay out of the repository.

Later on 2026-12-23 the same agent put the light into the release's builds (`TAKES[2]` in
`rtl/fast_design.v`, #241) from the table in #241 and our own sources, nothing else. Archive SHA-256
`ed0b2aa4c118678f087c81ceaec4472b1d55756d8198b3074c94c3e6684da071`: builds 238 and 239, whose
bitstreams stay out of the repository.

Later on 2026-12-23 the same agent added the lanes in use (`rtl/fast_modes.v`, `rtl/fast_design.v`,
word 10 in `gateware/stream/rtl/stream_core.v`, #241) from the plan in #241 and our own sources,
nothing else. Archive SHA-256
`5b35b4e656072ef4e205547f86392f81d42f28e71ec0444d8e4dcd90c0167213`: builds 240, 241 and 242, whose
bitstreams stay out of the repository.

On 2026-12-29 an AI agent (Claude) wrote the build for the DLA-16 Plus (`dla16/`, `build_dla16.tcl`,
`sim/check_dla16.sh`, #454) from our own sources and `devices/fnirsi-dla/docs/pinout.md`. The input pins
and which pin of a pair is sampled are facts from the open firmware project credited there (MIT); no
line of its code or constraints was opened for this or copied. Which bank a pin is in comes from our own
readout of a DLA-32 Plus, in the same document.

On 2027-01-02 an AI agent (Claude) wrote the release of held inputs (`rtl/pin_release.v`,
`rtl/input_release.v`, `constraints/input_release.fdc`, #449) from our own sources and measurements. It read
in the suite's library on the build server what the FPGA's own oscillator is called, its ports, its divider
and its 400 MHz (`GTP_OSC_E1`), and took the names of the pin settings from the suite's messages. Nothing was
copied; the model in `sim/input_release_tb.v` is our own. The datasheet DS02001 of the FPGA was read for the
pins' leakage.
