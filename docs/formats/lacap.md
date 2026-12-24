# The `.lacap` format

Logica's own capture format (ADR 0005): a single-file container, not a ZIP, so that single chunks
can be read by offset, files can be larger than 4 GB, and nothing is unpacked on open. This is the
format version 1.1 (1.0 plus run records, #175). It is implemented in `crates/core/src/lacap.rs`, next to the capture store,
because the store writes its chunks straight into it
([architecture](../architecture.md#storage)).

`.lacap` is a stable interface: a capture saved by an earlier release opens in every later release
of the same major version ([RELEASING.md](../../RELEASING.md#versioning)).

## Layout

All integers are little-endian.

```
header      "LACAP\0\r\n", u16 major (1), u16 minor (0 or 1, see Versions), u32 reserved     16 bytes
blobs …     each: u32 type, u32 flags (0), u64 payload length, payload, u32 CRC-32 of payload
              (the payload is everything after the length field: the type's own header fields
              below and its data, so the CRC protects both)
              type 1  chunk:          u32 channel, u32 kind (1 offsets, 2 bits), u64 base sample,
                                      u8 entry level, 3 reserved, u32 transitions, then the u32
                                      offsets or the 2 MiB of raw bits
              type 2  LOD (fine):     u32 channel, u32 shift (8), u64 base sample, u32 buckets,
                                      u32 reserved, u16 counts, packed start levels (a working
                                      file also holds coarse ones, shift 16 and 256 buckets,
                                      which no table refers to)
              type 3  annotations:    reserved for cached decoder output; not written
              type 4  channel table:  u32 channel, u32 chunk count, u32 record size (40), u32
                                      record count (1.1; 0, as in every 1.0 file, means one
                                      record per chunk); then the records in chunk order, each
                                      40 bytes: a chunk record — u8 kind (0 quiet, 1 offsets,
                                      2 bits), u8 entry level, u8 exit level, u8 flags (bit 0:
                                      has a fine LOD), u32 transitions, u64 offset and u64
                                      length of the chunk blob, u64 offset and u64 length of
                                      the fine LOD blob (0 and 0 where there is none) — or a
                                      run record (1.1) — u8 kind 3, u8 level, u8 level again,
                                      u8 0, u32 0, u64 chunks (how many quiet chunks it stands
                                      for), 24 bytes of 0; then for every non-quiet chunk, in
                                      chunk order, its coarse LOD (256 u16 counts, 32 bytes of
                                      packed start levels)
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
  the file, and that the records cover exactly the chunks of the capture.
- **Optional index keys.** `capture.failure` (why a capture ended in failure, a string) is written
  only when there is one; files without it open as before (in a file saved before the key existed,
  its absence on an `aborted` capture does not say that the person stopped it), and a reader that
  does not know it ignores it (the index reader does not refuse unknown keys), so it needs no version bump.
  `capture.limit` (`{ resource: "memory" | "disk", message }`, the capture guard ended it, ADR 0018)
  is the same. `firstSample` (top level) is where the kept part of a ring capture begins, a chunk
  start: the capture kept its newest part only, its sample numbers stay those of the whole capture,
  and every channel table begins with one quiet run (or quiet records) over the dropped chunks, at
  the level the kept part begins with. A reader refuses levels before it; one that does not know
  the key shows that run as a flat line. A `firstSample` that is not a chunk start within the
  capture, or with transitions before it, is damage.
- **Quiet stretches: run records (1.1).** A run record stands for a run of quiet chunks at one
  level, starting at the chunk after the previous record's last one; it has no blob and no coarse
  LOD. It has no position of its own, so runs can neither overlap nor leave gaps. A table with run
  records has one record per summary of the store (a single quiet chunk stays a quiet record), so
  its size follows activity: 2^50 samples on 2 channels with 4 edges is a file of about 3 kB, where
  a record per chunk would be 2.5 GiB per channel. Tables are written and read a piece at a time
  (the CRC first, then the records), and the store holds a run as one summary, so neither saving
  nor opening needs memory or time per chunk.
- **What a run record may say.** Its chunks are at least 1 and at most what the table has not yet
  covered; its two levels are equal and 0 or 1; the flags, transitions and the last 24 bytes are
  0; its level continues the previous record's exit level; the record count is at most the chunk
  count, and the records fit the blob. Anything else is refused as damage with the reason, for
  example "the run at chunk 2 reaches past the end of the capture" or "its records cover 4 of the
  6 chunks the capture needs". A table may claim 2^53 samples in one run record: that is a valid
  quiet line and costs one summary; the index's sample count stays capped at 2^53. Nothing is
  sized from a count the file claims.
- **Versions.** Readers refuse newer major versions with a clear message. Blobs are reached only
  through the tables, so unknown blob types are skipped by construction. A file is written as 1.1
  only when it holds a run record, and run records are written only when they spare at least
  2^15 records (1.25 MiB) over all channels (`RUNS_FROM`): ordinary captures (one quiet channel
  up to 2^39 samples, 92 minutes at 100 MHz) are 1.0 files that older builds read, and a file
  without run records is at most 1.25 MiB larger than one with them. Saving in place writes the
  header's 1.1 before the first run record and never lowers it, so an interrupted save leaves a
  1.1 header over 1.0 content, which reads. The index's `version` is that of its own save. A run
  record in a file whose header says 1.0 is refused. This build reads 1.0 and 1.1; a file of a
  newer minor (1.2 and up) that it cannot read is reported as saved by a newer version, not as
  damaged.
- **What builds before 1.1 say about a 1.1 file.** They read only the major version, so they try
  the tables and refuse the file as damaged, naming the first channel with run records:
  "This .lacap file is damaged: the channel table of channel 0 is unusable: its records are cut
  short." When a channel has many active chunks after its runs, the reason may instead be "the
  coarse level of detail is cut short" or "chunk N has an unknown kind" (measured with
  `logica inspect` of the build before #175). Under RELEASING.md this is not a breaking change:
  every file an earlier release wrote still opens, and a new minor of `.lacap` is a MINOR change.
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
