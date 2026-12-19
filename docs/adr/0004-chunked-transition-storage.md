# ADR 0004: Chunked transition storage with per-chunk level of detail

Status: accepted

## Context
Signal Detective stores each channel as one array of global 32-bit edge indices: simple and fast,
but capped at 2^32 samples, not cheaply appendable, and slow to draw zoomed out on very dense
channels. Captures here reach several billion samples per channel and grow while capturing.

## Decision
Store transitions per channel in fixed chunks of 2^24 samples, as chunk-relative 32-bit offsets,
falling back to raw bits for chunks denser than the raw form, and nothing for quiet chunks; a run
of quiet chunks shares one summary. Keep a coarse level of detail resident for every active chunk
(a capture being written keeps it in the chunk cache instead: ADR 0018)
and a fine one for dense chunks only, so LOD memory follows activity. Details in [architecture](../architecture.md#transitions-chunked-adr-0004).

## Consequences
- Memory is proportional to activity, never above the raw size: a run of quiet chunks is one
  summary (#166), so a quiet line costs the same for a second as for a month. The length limit is
  the one sample indices have anyway, 2^53 samples (about 104 days at 1 GHz); the store refuses a
  longer capture with a reason (#145). Until #166 every quiet chunk kept its own 64-byte summary,
  which capped the store at 2^44 samples.
- The `.lacap` file follows activity too: format 1.1 (#175) writes a run of quiet chunks as one
  run record in the channel table, so 2^50 quiet samples cost 40 bytes per channel, not 2.5 GiB.
  Format 1.0 had a 40-byte record per chunk; a file is still written as 1.0 when run records
  would spare less than 1.25 MiB, so ordinary captures stay readable by builds before 1.1, which
  refuse a 1.1 file as damaged ([formats/lacap.md](../formats/lacap.md)).
- Appending while capturing is cheap; eviction to disk is per chunk.
- Every reader (measurements, detectors, decoders, the waveform) goes through chunk-aware cursors
  and edge streams.
