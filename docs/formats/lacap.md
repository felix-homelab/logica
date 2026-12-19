# The `.lacap` format

Logica's own capture format (ADR 0005): a single-file container, not a ZIP, so that single chunks
can be read by offset, files can be larger than 4 GB, and nothing is unpacked on open. This is the
format version 1.0. It is implemented in `crates/core/src/lacap.rs`, next to the capture store,
because the store writes its chunks straight into it
([architecture](../architecture.md#storage)).

`.lacap` is a stable interface: a capture saved by an earlier release opens in every later release
of the same major version ([RELEASING.md](../../RELEASING.md#versioning)).

## Layout

All integers are little-endian.

```
header      "LACAP\0\r\n", u16 major (1), u16 minor (0), u32 reserved                    16 bytes
blobs …     each: u32 type, u32 flags (0), u64 payload length, payload, u32 CRC-32 of payload
              (the payload is everything after the length field: the type's own header fields
              below and its data, so the CRC protects both)
              type 1  chunk:          u32 channel, u32 kind (1 offsets, 2 bits), u64 base sample,
                                      u8 entry level, 3 reserved, u32 transitions, then the u32
                                      offsets or the 2 MiB of raw bits
              type 2  LOD (fine):     u32 channel, u32 shift (8), u64 base sample, u32 buckets,
                                      u32 reserved, u16 counts, packed start levels
              type 3  annotations:    reserved for cached decoder output; not written
              type 4  channel table:  u32 channel, u32 chunk count, u32 record size (40), u32
                                      reserved; per chunk a 40-byte record: u8 kind (0 quiet,
                                      1 offsets, 2 bits), u8 entry level, u8 exit level, u8 flags
                                      (bit 0: has a fine LOD), u32 transitions, u64 offset and
                                      u64 length of the chunk blob, u64 offset and u64 length of
                                      the fine LOD blob (0 and 0 where there is none); then for
                                      every non-quiet chunk, in chunk order, its coarse LOD (256
                                      u16 counts, 32 bytes of packed start levels)
index       raw-deflate JSON (camelCase keys): format "lacap", version [major, minor], chunk
            size (2^24), sample count, initial level per channel (needed when there are no
            chunks), capture metadata (channels, segments, notes, …), where each channel table
            blob is ([offset, length] per channel), and the session state saved with the capture
            (decoder instances, virtual analog channel definitions, markers, range notes)
footer      u64 index offset, u64 index length, u32 CRC-32 of index, u32 reserved, "LACAPEND"
```

What a chunk, its kinds and the levels of detail (LOD) mean is in
[architecture](../architecture.md#transitions-chunked-adr-0004).

## Details

- **Encodings.** CRC-32 is the ZIP/zlib one (polynomial 0xEDB88320). 64-bit values stay below
  2^53. Packed start levels: bit k of byte k / 8 (least significant bit first) is the level at the
  start of bucket k. Offsets are the chunk-relative transition positions, ascending; raw bits are
  least significant bit first, sample 0 of the chunk in bit 0 of byte 0.
- **Opening** reads the footer, the index and one table per channel; chunks and fine LODs are read
  by offset when needed, with their CRC checked; a bad one is reported by name ("Chunk 3 of channel
  2 … is damaged").
- **Checks on open.** Every table is checked against itself and the index: chunk count from the
  sample count, kinds, transition counts within the limits of their kind, exit level = entry level
  flipped once per transition, each chunk's entry = the previous chunk's exit, blob places inside
  the file.
- **Optional index keys.** `capture.failure` (why a capture ended in failure, a string) is written
  only when there is one; files without it open as before, and a reader that does not know it
  ignores it (the index reader does not refuse unknown keys), so it needs no version bump.
- **Quiet stretches.** The table has a record for every chunk, so it grows with the length of a
  capture: 40 bytes per chunk of 2^24 samples per channel, about 40 MiB per channel for 2^44
  samples. Tables are written and read a piece at a time (the CRC first, then the records), and
  the store holds a run of quiet records as one summary, so neither saving nor opening needs
  memory per chunk.
- **Versions.** Readers refuse newer major versions with a clear message. Blobs are reached only
  through the tables, so unknown blob types are skipped by construction.
- **Saving** appends new or changed blobs, new channel tables, a new index and a new footer; old
  ones become dead space. "Save as" writes a compact copy.
- **Interrupted saves.** If saving is interrupted, the file ends in a partial append. The reader
  scans back for the last complete footer (its magic, an index that ends right before it, and the
  index CRC) and opens that state with a note; the next save cuts the partial append off before
  writing. The footer is written last, so a footer magic at the very end whose index fails its CRC
  is damage, not an interruption: the reader still falls back to an earlier save if there is one,
  and otherwise reports the damage.
- **Working files.** A capture being recorded or imported lives in a working `.lacap` in the data
  folder; saving there appends the chunks still only in the cache (for a small capture, all of
  them), then tables, index and footer.
- **Virtual analog channels** (ADR 0010) are saved as their definitions only; their values are
  computed again on open, so they need no blob type. A reader that does not know the key ignores
  it.
- **Decoders** are saved as their settings (protocol, channels, settings, name, the format their
  data is shown in); their output is decoded again on open.

## Looking inside

The file cannot be opened with `unzip`. `logica inspect <file> --index` prints the index of the
last complete save as stored, without opening the capture, and says on stderr when the end of the
file is an interrupted save. Without `--index`, `inspect` summarises any capture file Logica can
open; `--json` prints that summary as the command API's capture summary.
