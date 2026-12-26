# ADR 0018: Bounded live capture

Status: accepted (the guard, ring captures and coarse levels of detail through the cache; paging
the summaries themselves is not decided yet, issue #186)

Amends [ADR 0004](0004-chunked-transition-storage.md) and [ADR 0005](0005-single-file-capture-container.md).

## Context

A live capture had no limit, no warning and no message when it filled memory or disk (#185, #186).
Measured at 100 MS/s on 32 channels, its resident memory grows 0.3 to 0.6 GB an hour whenever its
channels have an edge in most chunks, decoders add about ten times that, and the working file grows
from 0.13 GiB an hour (a sparse bus) to 1.4 TiB an hour (every sample a transition). The 2^53-sample
ceiling of the store is years away; memory or disk run out three to four orders of magnitude
sooner. When the disk filled, chunks were lost and the capture stayed unfinished. Running out of
memory aborted the engine process. #193 made a full disk lose nothing; this record is about not
getting there.

## Decision

**The engine guards a running capture** and ends it before memory or disk run out:

- **What it watches**, at most once a second while a capture runs:
  - the memory the engine counts it holds for capture data (the store's summaries, coarse LODs and open chunks, the chunk cache, decoded frames and value series);
  - the free space on the disk with the working folder.
  - Counted memory, not what the system reports for the process: a count is the same on every machine and in tests. The free space comes from a platform call of our own (`formats::system`), since `core` does no I/O.
- **Thresholds**, constants in `crates/engine/src/guard.rs`, set per engine in `EngineConfig::guard`; a host may override them with `LOGICA_GUARD`:
  - warn when capture data takes half of the machine's memory, end at three quarters;
  - warn when the disk has less than 10 GB free, end below 5 GB, so the capture can still be saved.
- **A warning** comes once per capture and resource. It is a note on the capture, and a `capture.limit` event with `stage: "warning"`, the amounts, the sentence and the time left at the rate of the last ten seconds.
- **The end** stops the capture as a stop does, keeping everything that arrived. It is a `capture.limit` event with `stage: "ended"`, then `capture.done`.
  - The capture is `aborted` and carries `limit: { resource, message }` in its summary, its saved file and `capture.done`.
  - That is apart from `failure`, which stays a device or write failure, and from a stop by the person, which has neither.
- **Commands and history.** No command is involved, so there is no lease, no actor and no undo (ADR 0008): the engine ends the capture as a device failure does.

**A ring capture keeps only its newest part** (`capture.start` with `keep: { seconds?, megabytes? }`), so a capture until stopped can run on without the guard ending it:

- **Whole chunks.** After the decoders took in what arrived, the engine drops the oldest chunks beyond what is kept, as far as every channel completed them (`CaptureStore::drop_before`). It keeps between the amount asked and one chunk (2^24 samples, 0.17 s at 100 MS/s) more. `megabytes` counts the chunks' payloads and fine LODs, wherever they are.
- **Sample numbers stay.** The dropped chunks become one quiet run from chunk 0 at the level the kept part begins with, and `first_sample` says where that part begins. Nothing is renumbered: the trigger, markers, cursors, decoded frames and undo entries keep meaning what they meant. This is the maintainer's choice of #186 (the alternative was to number from the kept part).
  - Reading a level before `first_sample` is refused with the reason. Edges and transitions there are none; the level of detail draws it flat. Commands default their ranges to the kept part.
  - Decoded frames and packets that began before it are forgotten, also when they end in the kept part, and a stacked decoder's place in the one it reads follows. Value series drop whole pages they no longer need.
  - When the capture ends, its decoders and virtual analog channels are computed again from the kept part, as they are when its saved file is opened. A live decode knows what came before the cut: it is in step in the middle of a packet, numbers its packets from the capture's start and counts the problems of the dropped part. A file cannot hold that, so the same capture said something else once saved and reopened (#230). It takes as long as opening the file (1.2 s for 2 million UART bytes on an M-series Mac).
  - A decode of a ring capture begins at `first_sample`, with the level each channel had just before it, like one of any capture that begins in the middle of traffic: a packet that lost its beginning is not completed from what is gone. An edge exactly at `first_sample` counts.
  - The trigger, a marker or an undo entry in the dropped part stays as it was. A measurement there says that the part was dropped; the capture gets a note when its trigger was dropped.
- **Disk.** A ring capture's working file is kept in segments of 1 GiB of one address space (`formats::segmented`). Blobs of dropped chunks are released (`RandomAccess::release`), and a segment whose blobs are all released is deleted. The disk holds the kept part, what was saved and at most a segment more.
- **Saving** is a compact copy, as for every live capture. The index records `firstSample` and the tables begin with the quiet run, which a build that does not know the key shows as a flat line. `.lacap` needs no new version.
- **Not undoable.** `keep` is part of `capture.start`, which ADR 0008 already defines as not undoable; what is dropped cannot come back.

**A capture being written keeps its coarse levels of detail in the chunk cache**, not resident.
They were 544 of the about 700 bytes a channel held per chunk with an edge (ADR 0004 kept them
resident for every active chunk):

- A completed chunk's coarse LOD goes into the cache with its payload, is written to the working file when pushed out (a LOD blob of shift 16), and is read back by readers that need it: the level at a multiple of 2^16 samples, transition counts over whole coarse buckets, saving the channel table.
- A capture read from a file holds them with its summaries as before: they come with the channel table, whose one checksum covers them all, and that capture does not grow.
- Measured, 32 channels at 100 MS/s with an edge on every channel in every chunk, 589 s of data (`crates/core/tests/resident.rs`): the heap beyond the cache grows 38 KB/s (0.14 GB an hour) instead of 150 KB/s (0.54 GB an hour).
- What is left is the summaries themselves, about 104 bytes per channel and chunk with an edge. Paging them through the cache in table pages (#186, F-A) makes resident memory flat; it needs the blob places of a page's chunks fixed before the page leaves memory, and is a change of its own.

## Consequences

- A capture never takes the machine down with it. With a disk that keeps 5 GB free, saving to that disk works for captures whose working file is smaller than that, and a capture can always be saved to another disk.
- Clients learn of both stages:
  - the window from the event and the summary;
  - MCP clients from the resource update of the capture's summary, and a client waiting in the capture tool from a progress message.
- The contract grows additively: one event, one optional field on the summary, the event and `.lacap`'s capture metadata. Older builds ignore the field. Ring captures add `keep` to `capture.start`, `firstSample` to the summary and an optional top-level key to `.lacap`'s index.
- A ring capture at a steady rate holds steady memory and disk. While it runs, only the decoders' problem counts and the history grow with its length.
- The limits are what this machine allows, not what the person chose: a setting for them can follow without changing the engine.
