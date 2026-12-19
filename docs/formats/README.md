# File formats

What Logica opens and saves. Its own format, `.lacap`, is specified in [lacap.md](lacap.md).

## Open

The importers are in `crates/formats` (`logica-formats`), one module each, with a `PROVENANCE.md`
next to the code. Each reads through the random-access file interface of `logica-core`, streams
into a capture store, records surprises as capture notes, and fails with a message written for the
person. Never a blank screen.

| Format | Module | Notes |
|---|---|---|
| `.lacap` | `logica_core::lacap` | Logica's own; read by offset, nothing is unpacked ([lacap.md](lacap.md)) |
| FNIRSI `.demo` | `demo` | A ZIP; per-channel 1-bit blocks of 8,388,608 samples; a block bitmap; a start-up artefact that is excluded from analysis; saved decoders (shown for comparison, never used for detection; their display presets are listed but not applied) |
| sigrok `.sr` | `sr` | A ZIP: `version` (2), `metadata` (INI: samplerate as text with unit, unitsize 1 to 4, `probeN` = channel on bit N-1), `logic-1-N` files of packed little-endian samples. Analog channels are noted and ignored; more than 32 channels are refused |
| VCD (IEEE 1364) | `vcd` | Text, read in two passes; `$timescale`, scopes, `$var`; one-bit variables become channels, vectors one channel per bit (named `name[k]` after the declared range, least significant first); x and z read as low (counted in a note); reals skipped; sample 0 is the first timestamp and one sample is the greatest common divisor of the time steps; the last timestamp is a sample of its own only if values change there. A name used in more than one scope gets its scope path (`top.sub.en`); declarations sharing an identifier each get a channel. Extended VCD (strengths) is not handled. A file with more than 65,536 signal bits, or a span past 2^53 samples (a timestamp far beyond the rest), is refused with the reason; a far timestamp below that is a long quiet stretch, one summary in memory and one run record in a saved `.lacap` |

The ZIP reader (`zip`) is Logica's own, written for these two formats; it uses `miniz_oxide` to
inflate and `crc32fast` for the checksums.

Importers for third-party formats follow the clean-room rule: published specifications and our own
sample files only ([clean-room.md](../development/clean-room.md)).

Not supported: CSV and raw binary. None is promised.

## Save and export

| Format | Notes |
|---|---|
| `.lacap` | Everything: data, decoders with settings, virtual analog channel definitions, markers, notes. Saving is in place or as a new file |
| CSV of virtual analog values | `analog.export`: one table with the time in seconds, the sample index, and per channel its value in its unit and, where the source reads codes, the raw code; a row wherever any channel has a new value, each column holding its value until its next one, a gap as an empty cell |

Exporting a capture to `.sr`, VCD or CSV, and decoded packets to CSV or JSON, does not exist yet.

## From the command line

`logica convert <in> <out>` converts any format Logica reads to `.lacap`; `logica inspect <file>`
says what a capture holds; `logica open <file>` hands a file to the app, as a double-click does
([command line](../user/cli.md)).
