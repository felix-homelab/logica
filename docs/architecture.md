# Architecture

How Logica is built: the engine and its clients, the data model and storage, and the protocol
engine. Decisions and their reasons are in [adr/](adr/README.md).

> **Status of the window.** The desktop window (Electron, React) is in `apps/desktop` and still
> being built up; [development/ui.md](development/ui.md) says what it can do and what is pending.

## One engine, many clients

Everything the instrument can do is a **command** on the **engine**. The desktop window, the MCP
server, the command line and the tests are all clients of the same command API; nothing is
reachable only from the window (ADR 0001). The engine is Rust; the window is Electron with React
(ADR 0002).

```
 ┌──────────────────────────────── desktop app (Electron) ─────────────────────────────────┐
 │                                                                                         │
 │  window (renderer, React) ◀──MessagePort──▶ engine process (utilityProcess)             │
 │     sandboxed, no Node                        Node host ─▶ Rust ENGINE (Node-API module)│
 │     preload: typed command API only             ├─ drivers ─▶ USB                       │──▶ device
 │                                                 ├─ capture store (disk)                 │
 │  main process: windows, menus, dialogs,         ├─ undo history, leases                 │
 │  file associations, updates, lock file          └─ MCP server (HTTP /mcp)               │
 └─────────────────────────────────────────────────────────┼───────────────────────────────┘
                                                           │ 127.0.0.1, token
 Claude Code ──stdio──▶ `logica mcp` (relay) ──────────────┤ starts the app if it is not running
 other agent ──Streamable HTTP─────────────────────────────┘

 headless (CI, no display, or --headless): `logica mcp --headless` ─▶ same ENGINE, no Node
 file tools: `logica convert` / `logica inspect` ─▶ ENGINE in-process
 `logica open <file>` ─▶ the app, like a double-click (starts it if it is not running)
```

### Processes

| Process | Runs | Why there |
|---|---|---|
| **Main** (Electron) | Windows, menus, native dialogs, file associations, auto-update, the lock file, keeping the computer awake | Electron requires it; kept thin so the window never stalls behind engine work |
| **Engine** (Electron `utilityProcess`) | A thin Node host that loads the Rust engine as a Node-API module (`crates/node`). The engine runs its own threads: devices, file I/O, the MCP HTTP server | Off the main thread; can crash and restart without taking the window down |
| **Renderer** | React UI, waveform drawing | Sandboxed, context isolation, no Node. Reaches the engine only through the command API from the preload |
| **`logica`** (standalone Rust binary) | `logica mcp`: a stdio-to-HTTP MCP relay to the app, or a headless engine. `logica open`: hands a file to the app. Other subcommands: the engine in-process | Agents over stdio, CI, file conversion; needs no Node |

In the Node-API module, commands run on libuv's worker threads and resolve a Promise; events reach
the host by long poll (`nextEvents`), so the engine's threads never call into JavaScript. The
window and the engine process talk over a `MessagePort`, so command traffic does not pass through
the main process.

### Staying awake

While a capture runs or waits for its trigger, whoever started it and however many there are, the
app keeps the computer from going to sleep by itself (#518): a computer that sleeps takes in no
data, and a trigger that fires then is lost. The screen may turn off. It does so on battery too,
so a trigger that is left waiting on a laptop uses up its battery.

The engine counts the captures under way (`Underway`) where that can be asked without its lock,
which a command that waits for a capture holds. A capture is counted from the start of its device
until it is over, however it ends: complete, stopped, closed, failed or its analyser unplugged.
The engine process looks four times a second and tells main (a message of its own, not a
command), and main holds Electron's `powerSaveBlocker` (`prevent-app-suspension`) while the answer
is yes. Main releases it too when the engine process ends, for whatever reason. The window says
"Keeping the computer awake" meanwhile.

It does not stop a sleep that somebody asks for: closing a laptop's lid, choosing Sleep, shutting
down, or a battery that runs out. On Linux it needs a desktop that takes such a request. The
engine without a window (`logica mcp --headless`, the other `logica` subcommands) does not keep
the computer awake.

### Quitting

Every way out of the app (menu and shortcut, the last window closed, the system shutting down or
logging out, and the quit after which an update is installed) ends the engine in order before its
process is ended: main sends the engine process a message of its own, not a command. It has two
steps.

First (`Engine::shut_down`, 2.5 s; main ends the process after 3 s without an answer, so a device
that does not answer or a long command cannot keep the app open) the engine:

- asks every capture to stop, also one that a command waits for, and from then on starts no
  capture and connects no device;
- switches off the outputs that were on and closes the devices, each on a thread of its own.

Then, with every device closed, it saves (`Engine::keep_captures`) into `kept/` in the folder of
working captures each capture that was running, and each the person was told is kept when the app
asked about unsaved changes, should it have ended while the question was open. A capture without a
sample is not saved. A working file is completed and moved there. A ring capture's working file is
several files, so it is copied, under a temporary name that the next start removes if the copy was
cut off; that takes as long as writing it does and needs the room on the disk. `.lacap` is one
file, so it cannot name those several without a change of the format. The working files are
removed once the copy is there. Saving has no time limit: after half a second a window says that
the capture is being saved, and closing it quits without it. If a capture cannot be saved, the app
says so before it ends.

A save or an export that is under way when the app quits is waited for in the same way, with the
same window, before the devices are closed. Their outputs do not wait for it: the captures stop
at once, and the outputs that are on go off within a moment, as the engine keeps those devices
where they can be reached without its lock, during any command that can take long and from the
end of a capture until the engine takes the device back.

What a ring capture of an earlier run left in the folder of working captures (`c1.lacap.1` and on,
with its `c1.lacap`) is removed when the app starts. Only the one app that holds the data folder
does that; a windowless engine works in a temporary folder. An ordinary capture's `c1.lacap` that
was still open at the end stays until a capture gets the same number, which empties it.

A note beside each saved file stays until the app has listed it under Recent, at the end of the
quit or else at the next start. The files in `kept/` stay until the person deletes them.

While firmware is written, closing the window or quitting asks first, as it cuts the update off.
On Windows a shutdown or log-off closes no window: the engine gets the same message, and the time
Windows leaves.

`logica mcp --headless` takes the first step when its agent leaves and on Ctrl-C, SIGTERM or
SIGHUP. It keeps no captures, which lie in a temporary folder.

### Shared session

The window and every agent attach to the same engine session. A capture an agent starts appears in
the window as it streams in; a cursor the person places is visible to the agent through the
`session` tool. Every command carries an **actor** (`user`, `agent:<client name>`, `cli`), so the
activity feed can say "Claude set the sample rate to 10 MS/s" and the person can see, undo and stop
what an agent does.

There is one engine per desktop (ADR 0007). When the app is not running, `logica mcp` starts it
(minimised) and relays to it. A headless engine runs only with `--headless` or without a display.

### Undo history and device leases (ADR 0008)

- Every mutating command returns its inverse. The engine keeps one history with the actor of each
  entry; `history.undo` and `history.redo` work on it, by default on the actor's own last action,
  or on any entry by id. Captured data, hardware actions and file writes are not undoable and say
  so. The history keeps the latest 10,000 entries; an older one can no longer be undone and the
  error says it is gone. An entry is a few small JSON values and holds no capture data; measured
  in a soak, one costs about 1.8 KB, so a full history holds about 20 MB (older engines, before
  the cap, grew by that much per 550 entries without end).
- Hardware commands (`device.configure`, `capture.start`, `output.*`, `device.checkInputs`,
  `device.reload`) need the device's lease. The
  first actor to use a device holds it; others get a clear "in use by …" error. The person can take
  the lease at any time. Analysis state has no locks: last writer wins, visible and undoable.
- A driver that panics during a capture leaves no handle to use. The engine disconnects the device
  and keeps why until it is connected again (`disconnectedWhy` in the device list): its outputs
  are then not known to be off, and nothing reports them so. The lease stays, as after any failed
  capture.
- A device that was unplugged comes back under the same id, but the open handle is dead for good. The
  driver says so (`Device::gone`; over USB by the computer's own list, as the error does not always tell).
  The engine asks after a failure, before `device.connect` and `device.configure` use the handle, and at
  `device.list`. It then closes the handle, frees the lease and sends `device.disconnected`, and the next
  connect opens the device anew.
- A DLA with Logica's firmware can hold inputs HIGH whatever is on their wires (#449). A driver that
  can tell says which (`Device::held_inputs`; for the DLA, 1 ms of every input at the highest
  threshold, about 9 V, so a signal above that looks the same), and the device list has them
  (`heldInputs`, event `device.inputs`). The engine asks once when connecting, and after a capture
  only when an enabled input stayed HIGH from start to end and is held by what it knows (or it knows
  nothing): a healthy input does not become held while the analyser keeps its supply, and a held one
  that reads LOW or shows an edge is free without asking. `device.checkInputs` asks on request.
  `device.reload` loads the FPGA's design anew, which frees held inputs whose wires are off or LOW,
  switches every output off, leaves threshold and settings as they were, and asks again. Neither runs
  during a capture. One that fails leaves the list as it was and says so. Reloading writes nothing to flash, so it is no `firmware` command.

## Repository layout

```
crates/
  core/        logica-core: data model, chunked capture store, level of detail, the .lacap
               container, measurements, the trigger search, value series and scaling of virtual
               analog channels.
               No I/O of its own; builds for WebAssembly.
  protocols/   logica-protocols: bus grouping, detectors, streaming decoders, stacked decoders,
               custom protocols, virtual analog sources and ADC presets, queries, the byte
               analyser, protocol knowledge, signal generators. No I/O; builds for WebAssembly.
  formats/     logica-formats: importers for other tools' files (FNIRSI .demo, sigrok .sr, VCD,
               an own ZIP reader), and `fs::StdFile`, the random-access file interface of core
               on real files.
  device/      logica-device: the driver interface (drivers, devices, capabilities, sinks, the
               USB `Transport` trait), the real USB transport on nusb (`usb`) and the replay
               transport for tests (`usb::replay`).
  engine/      logica-engine: sessions, device manager, capture pipeline, decoder orchestration,
               the command API and its contract, events, actors, undo history, leases, PNG
               rendering for `render`.
  mcp/         logica-mcp: the curated MCP tools, resources and prompts, `run_command`, the HTTP
               server, the lock file and the stdio relay (ADR 0006).
  cli/         logica-cli: the `logica` binary.
  node/        logica-node: the Node-API binding that loads the engine into the app.
devices/
  fnirsi-dla/  protocol/ (logica-fnirsi-dla-protocol: the wire frames and MCU packets, kept apart
               so firmware can share it), driver/ (logica-fnirsi-dla), docs/, fixtures/
  virtual/     protocol/ (logica-vla-protocol), driver/ (logica-vla-driver), analyser/ (the
               logica-vla program), docs/
  synthetic/   logica-synthetic: an in-process device that plays generated signals, for tests,
               the scale test and benchmarks
firmware/      bootloader/ (logica-dla-bootloader: for the DLA's CH569, runs on one
               analyser), application/ (logica-dla-firmware: the DLA's MCU firmware; runs
               on one analyser, captures on USB 3 with the design it starts from the analyser's flash)
gateware/      our FPGA designs for the FNIRSI DLA: the capture design of the DLA firmware
               releases, its parts, and designs for the bench
bench/         weact-h743/ (a test board that gives an analyser known signals)
apps/desktop, packages/api, packages/ui
               the window (Electron main, preload, renderer; generated TypeScript types of the
               command API; components and design tokens)
fixtures/      capture files and format fixtures for the tests
```

The Rust crates form one Cargo workspace (ADR 0012).

Dependency direction: `core` ← `protocols`; `core` ← `formats`; `core` ← `device` ← device
drivers (the virtual analyser and the synthetic device also use `protocols`, for its generators);
all of these ← `engine` ← `mcp` ← (`cli`, `node`). Drivers implement traits from `device` and
never depend on the engine. A device's `protocol` crate depends on nothing in the workspace it
does not need, so firmware can use it. Measurements (frequency, duty, pulse widths) live in `core`
because the `measure` commands need them without protocols; bus grouping is part of detection and
lives in `protocols`. `.lacap` lives in `core`, not in `formats`, because it is the capture
store's own on-disk form: the store evicts chunks straight into it.

### Services the engine gets from outside

`core` and `protocols` receive what they need: a random-access file interface
(`core::io::RandomAccess`: real files through `formats::fs::StdFile` in the engine, memory in
tests) and time as sample indices. Drivers get a USB `Transport`
([development/drivers.md](development/drivers.md)). Tests inject memory files and replay
transports. The data folder for working captures is passed in by the app (Electron's user-data
folder) and computed the same way by the command line; `LOGICA_DATA_DIR` overrides it.

What a running capture may still use is a question for the machine, which core does not ask:
`formats::system` reads the free space on the disk with the data folder and the size of memory,
with our own call of each system's function (`statfs` on macOS, `statvfs` on Linux,
`GetDiskFreeSpaceExW` and `GlobalMemoryStatusEx` on Windows, `/proc/meminfo`), and the engine compares them
with what the store counts it holds (`CaptureStore::resident_bytes`, the cache's bytes in use).

## The command API

- Each command has a name, an input and output type, a safety class (`read`, `capture`, `output`, `firmware`),
  whether it needs a device lease, and how to build its inverse (or that it is not undoable).
- **One contract for both languages.** The command and event types are defined in Rust
  (`crates/engine/src/contract.rs`, `schema.rs`); a JSON Schema is generated from them and checked
  in; the TypeScript types and client of `packages/api` are generated from that schema. A test
  fails when the generated contract is out of date. The engine validates every input against the
  contract, whichever client sent it.
- Reached in-process (tests, the command line, the headless engine) and over the `MessagePort`
  (window). Outside the app, only through MCP (ADR 0006): curated tools plus `run_command`, which
  runs any command by name with the same validation ([user/mcp.md](user/mcp.md)).
- Command groups: `session.*`, `device.*`, `capture.*`, `file.*`, `view.*`, `waveform.*`,
  `analysis.*`, `measure.*`, `decoder.*`, `protocol.*`, `analog.*` (virtual analog channels,
  ADR 0010), `search.*`, `marker.*`, `channel.*`, `output.*`, `history.*`, `lease.*`. The full list with
  schemas is the MCP resource `logica://commands`. MCP answers leave out a USB analyser's serial
  number: it identifies one piece of hardware, and answers reach whatever service the client
  uses. The device id stays; for an analyser with a serial number of its own it carries a short
  hash of it (`usb/sn-1a2b3c4d`), not the number.
- **Events** go to every attached client: `capture.progress`, `capture.done` (`stopped` is true
  whenever the capture ended early, a failure too; `failure` is set, with the reason, only when
  it failed; `limit` is set when the engine ended it before memory or disk ran out. `stopped`
  with neither is a stop by the person), `capture.limit` (the capture guard's warning
  and end, ADR 0018), `decoder.updated`
  and `analog.updated` (also on undo, redo, open and close), `view.changed`, `lease.changed`,
  `device.disconnected`, `device.inputs`, `command.executed`, and `state.changed`, which tells a window to read the
  session again after any recorded command, undo, redo or lease change.
- Versioned: `apiVersion` ("major.minor") in the handshake; additive changes only within a major
  version.
- Errors carry a code (`invalid-input`, `not-found`, `busy`, `failed`, …) and a message written
  for the person or agent, saying what to do.

## Data model

### Time

Inside the engine the unit is the **sample index** (`u64`). Seconds appear only at the edges
(window, MCP output, exports). Sample indices stay below 2^53, so they are exact as JavaScript
numbers in the window (about 104 days at 1 GS/s); the capture store holds captures up to that
length (ADR 0004). Each capture has a sample rate, a sample count,
an optional trigger sample (time 0 for the person) and segments (a capture can have gaps).

### Capture

| Field | Meaning |
|---|---|
| id, title | |
| source | device, file or synthetic, with a detail text |
| sample rate, sample count | the count grows while capturing |
| trigger sample | optional |
| channels | per channel: physical index, name, colour, enabled |
| segments | covered sample ranges |
| notes | format surprises, dropped data, artefacts; shown to the person and in MCP summaries |
| state | capturing, complete, aborted (ended early, kept up to there: the person stopped it, or it failed) |
| failure | optional: why a capture ended in failure, as a sentence. Present only on an aborted capture that failed (a device error, a write error, a driver that stopped); absent for a stop by the person, for a complete capture and in files saved before it existed. In such an older file an aborted capture without it is not known to be a stop; only its notes say. Saved in the `.lacap` index; an older build ignores the key. The notes still carry the Info "was stopped" or the Warning "failed: why" |
| artefact | a start-up artefact excluded from analysis (FNIRSI `.demo` captures) |
| saved decoders | decoder settings found in an imported file; shown for comparison, never used by detection |
| virtual analog channels | definitions of channels computed from the digital data (ADR 0010) |

### Transitions, chunked (ADR 0004)

Requirements: up to 32 digital channels, several billion samples per channel with no limit at
2^32, memory proportional to activity (quiet lines cost almost nothing), append while capturing,
read random windows quickly, draw any zoom level at screen speed.

Each channel's data is a sequence of **chunks** of 2^24 samples (16,777,216). A chunk is one of:

- **offsets:** the chunk-relative positions of its transitions, ascending `u32` in [0, 2^24);
- **bits:** the raw samples, 2 MiB, least significant bit first, with its transition count;
- **quiet:** no payload at all.

Every chunk also records its **entry level**, the level of the sample before it (for chunk 0, the
level at sample 0). An edge is the first sample at a new level, so an edge exactly at a chunk start
is offset 0, and every chunk can be read on its own.

- Offsets fit in 32 bits whatever the capture length; that removes the 2^32 limit.
- Above 2^19 transitions, offsets would take more than the 2 MiB of raw bits, so the chunk is
  stored as bits. Memory per chunk is never above the raw size. Incoming bits are first counted
  (one popcount pass over each word XOR its shifted self); only above 2^19 transitions is a block
  kept as bits, otherwise its offsets are extracted or the chunk stays quiet. So a quiet line
  delivered as bits (every `.demo` block) still costs nothing.
- Per channel, a resident **summary** per chunk: kind, entry and exit level, transition count,
  where the payload lives, and its coarse level of detail. A run of quiet chunks shares one
  summary (its first chunk and how many), so a quiet stretch costs the same however long it is,
  and memory follows activity, not length: a channel has at most two summaries per chunk with
  transitions, plus one. The summary of a chunk is found directly when no run precedes it and
  by a binary search otherwise. The store only appends, so a run is never split: it grows at the
  end in one step however far the data jumps, and the next chunk with a transition starts a new
  summary. Every reader steps over a run at once.
- Reading: level at a sample; a level cursor (amortised O(1) for increasing positions); edges in a
  range; an incremental edge stream; merged **edge batches** for decoders (sample, channel slot and
  new level per edge, plus `end`: every edge before `end` has been delivered; a batch never splits
  the edges of one sample; edges at the same sample come in slot order); windows of absolute
  edge positions for measurement and detection; and **words** of 64 samples of a channel with the
  level before them and the sample up to which nothing changes, for a search that compares many
  samples at once and passes over the rest.
- Writing: transition lists, per-channel bit blocks and packed samples, each continuing exactly
  where the channel's data ends. Data at sample 0 defines the initial level. Readers see every
  sample written on all channels, including the chunk still being written, so a live view is never
  a whole chunk behind.

### The trigger (#508)

`core::trigger` looks for a trigger in the store while the samples come in, for a capture whose
trigger Logica looks for instead of the analyser. The engine has the search in the capture's intake
(`search.rs`, below), but no command can ask for it yet.

A rule is 1 to 16 steps. One meaning holds for every analyser:

- A sample matches a step when all its conditions (low, high, rising, falling, change) hold on it.
  An edge compares with the sample before, so the capture's first sample has none.
- A step with an edge counts every sample that matches. A step of low and high only counts each
  time it becomes true, and at once if it is true at the first sample it looks at.
- A step is complete when it has counted to its count (1 to 255), and the next one looks from the
  sample after. The sample that completes the last step is the trigger.

A search goes through the store once, in as many looks as the samples take to come, and says from
which sample on nothing may be dropped yet. It finds the first trigger from a given sample on; the
next one is another search from the sample after. A stretch of lost samples holds its levels, so
no edge fires in it, and a change during it is an edge on the first sample after it. If the store
dropped samples before they were looked at, the search fails instead of passing over them.

In a running capture:

- **The intake looks after each delivery**, on its own thread, so no command holds the search up.
  While it waits, the capture keeps the time asked for before the trigger and drops older chunks, as
  a ring capture does. A trigger that comes sooner starts the capture with what there is.
- **The intake alone says what may be dropped**: what is further before the first sample the trigger
  can still be at than was asked for, and nothing more once it fired. The engine drops no more than
  that, since the trigger can have fired in samples it has not seen yet. While a command holds the
  engine up nothing is dropped, so the capture takes more memory or disk for that long and loses
  nothing; the capture guard still looks. Decoders may be behind by as much as is kept, or by one
  chunk if that is more.
- **The length counts from the trigger.** With its last sample there, the intake hands the store over
  as done and stops the device, which can take a moment longer; no view goes past the end. The engine
  cuts the store there when it gets it, before a decoder reads on, and the capture is complete. The
  intake does not cut it itself: a command may be reading an older view, and a cut takes the chunks
  that are not in the file yet from it. Stopped before the trigger, or ended by its device, the
  capture holds the newest part and has no trigger.
- **A trigger in lost samples or right after them** carries them (`trigger_lost`): what fired it may
  have happened in them. In a capture of several devices only those count that were lost by a device
  with a channel in the rule.

### Level of detail

Per channel and bucket: the transition count (saturating at 65,535) and the level at the bucket
start. Its memory follows activity, not length:

- **Coarse** (buckets of 2^16 samples, 256 per chunk, 544 bytes): for every non-quiet chunk.
  A capture being written keeps it in the chunk cache with the payload and writes it to the
  working file when it is pushed out (a LOD blob of shift 16, which only a working file holds);
  a capture read from a file holds it with the summary, from the channel table (ADR 0018).
- **Fine** (buckets of 2^8 samples): only for dense chunks (more than 4,096 transitions), kept in
  the same evictable cache as payloads and stored in `.lacap`.
- Other bucket sizes are derived by summing; sparse chunks answer from their offsets; quiet chunks
  need nothing. A query is exact for any bucket size. A saturated coarse bucket is answered from
  the chunk's fine level, which always exists then.
- A bucket that begins or ends between two samples of a level needs the chunk's payload, 2 MiB read
  back from the disk once the cache has pushed it out. An overview of a long capture would read
  nearly all of it, so `waveform.get` lines its buckets up with a level once they are four times as long
  as that level's: they begin less than a quarter of a bucket earlier, and `from` in the answer says where.

A global fine level would cost about 2 bytes per 256 samples per channel even on idle lines (about
330 MB for 5e9 samples on 8 channels); per-chunk levels avoid that.

### Annotations and packets

A **frame** has start and end samples, a lane (the channel it belongs under), kind, value, label,
detail, problems, and the packet and row it belongs to. A **packet** groups frames (a UART line,
an I2C transaction) with its bytes. Decoder output is paged, so `get_decoded` and the decoded
table read windows of it. A decoder's summary names its channels in the protocol's role order and
the lanes its data is drawn under, and carries the format its data is written in (ASCII, hex,
decimal or binary). A stacked decoder's summary has the channels of the decoder it reads, and
its lanes are every channel one of its frames is on.

### Value series (virtual analog channels, ADR 0010)

- A virtual analog channel belongs to a capture: id, name, colour, unit, source with its channels
  and settings, scaling, drawing style, row height, and for a math channel its expression. Only
  this definition is session state; the values are derived.
- Its values are a **value series** (`core::analog`): entries of a sample index (strictly
  increasing) and a number (`f64`: the fraction of full scale, or the measured quantity), in pages
  of 64k entries. Scaling is applied when the series is read, so changing `low`, `high`, `offset`
  or `gain` costs nothing.
- A value holds until the next entry. A gap is an entry of its own (stored as NaN), so drawing,
  measurements and math channels never bridge it.
- Level of detail per bucket of 2^16 samples, only for buckets that hold an entry: value count,
  minimum, maximum and whether a gap starts in it. An envelope query is exact for any bucket size.
- A series is held in memory, 16 bytes per entry (a PWM at 1 kHz for an hour: about 58 MB; a PDM
  microphone at 48 kHz for an hour: about 2.8 GB). Very long PDM series are the known limit.
- A series follows a live capture like a live decode and is computed again when a capture is
  opened or a definition changes; it is not written to `.lacap`.

### Storage

| Hot data | Cold data |
|---|---|
| chunk payloads and fine levels of detail in a least-recently-used cache with a byte budget (default 512 MB, adjustable), and the coarse levels of a capture being written; summaries always resident | a **backing**: chunks leaving the cache are written there and read back by offset |

Readers on other threads get a view (`CaptureStore::reader`, [ADR 0024](adr/0024-the-intake-owns-a-running-captures-store.md)):
the store as it is at that moment, which stays so while the writer goes on. The chunk tables are
kept in pages of 256 summaries that all views share, and the chunk being written is shared until the
writer adds to it. A view takes no data and never writes to the backing.

A payload is written to the backing only when it is pushed out of the cache (or at save), as a
`.lacap` blob, and its place is recorded in the chunk summary. Until then it is set aside, where
readers still find it. While data is being added the writer appends what was pushed out, also by a
reader; in a finished capture the reader does. The cache's lock is not held while the file is read
or written, so a slow disk holds up only whoever needs it. The item just inserted is never pushed
out by its own insertion.

When the backing cannot be written (a full disk), nothing is lost: the items that could not be
written go back into the cache, which from then on pushes out only items already in the backing,
and the store records why (`write_failure`). Reads go on working; the next data is refused with that
reason, so the engine ends the capture `aborted`, with the reason in `failure`. A channel that ran
ahead of the others when a capture failed is cut back to the last sample every channel has
(`finish_cut`), so the capture is finished, readable and can be saved to another disk. The engine
alone words `failure`: why, then that what was captured is kept if anything is, then after `Detail:`
the technical part for reports, where there is one; the window and the notes add nothing to it.

**Dropping the oldest chunks** (a ring capture, ADR 0018): `drop_before` drops whole chunks at the
head of every channel, as far as all of them completed theirs. They become one quiet run from
chunk 0, so sample indices stay those of the whole capture and nothing is renumbered;
`first_sample` says where the kept part begins. Reading a level before it is refused with the
reason, edges and transitions there are none, and the level of detail draws it flat at the level
the kept part begins with. Their payloads leave the cache and their blobs are released to the
backing: a ring capture's working file is a `formats::segmented::SegmentedFile`, segments of
1 GiB of one address space, and a segment whose blobs were all released is deleted.

**Going on in a new capture** (#508; nothing uses it yet): `continue_from` makes a new store from the
one being written, for the next capture of the same stream. It has what the older one has from the
chunk of a given sample on, keeps the sample numbers and takes the data that comes next.

- It begins at a chunk start, as a ring capture does, so it can have up to a chunk more than asked
  for. Where a chunk is no longer in memory it begins after that one: nothing is read back from the
  older capture's file to get more. `first_sample` says where it begins.
- Completed chunks are shared, not copied. The chunks being written are shared until one of the
  two stores adds to them; then they are copied once, as for a view.
- The older store is only read. It can be cut, finished, closed or deleted afterwards, and its views
  stay as they are; none of that reaches the new one.
- Each of the two caches counts a shared chunk in full, so the sum is more than the memory taken,
  never less. The memory is free when both let go. Each store writes the chunk to its own file.
- Only the store being written can go on: not a view, which can be behind it, and not a finished store.

Backings: memory (small captures, tests) and the `.lacap` file itself. A new capture is created
inside a working `.lacap` in the data folder: chunks evicted while capturing are appended as blobs,
and saving only appends the channel tables, index and footer (ADR 0005,
[formats/lacap.md](formats/lacap.md)). A channel table has a record per summary: a run of quiet
chunks is one run record (format 1.1), so a saved file, like memory, follows activity. An opened `.lacap` is read by offset; nothing is unpacked,
and nothing is written to it until the person saves.

A working file the engine made goes when its capture is closed, with all its segments, and when the
import it was made for fails: closing cannot be undone, a redo of an import reads the original file,
and a working file without a save in it cannot be opened. A file that was opened or saved to is the
person's and stays, also in the data folder. Quitting closes no capture, so the working files of
those still open stay (see [Quitting](#quitting)).

File access is synchronous positional reads and writes behind `RandomAccess`, so level cursors and
decoders stay plain sequential code. The window never holds capture data, only what it is drawing.

### Capture pipeline and ingest

```
driver ── raw blocks (packed samples / per-channel bits / transitions) ──▶ bounded queue ──▶ intake
   intake: unpack → per-channel transitions → chunk store → level of detail
   engine: views of the store, news of the capture
        └─▶ streaming decoders (fed as data arrives) ──▶ frames and packets
        └─▶ virtual analog sources (the same way) ──▶ scaling ──▶ value series
        └─▶ events (progress, done) ──▶ clients
```

- Drivers hand over raw blocks in one of three shapes: **packed samples** (1, 2 or 4 bytes per
  sample, one bit per channel), **per-channel bit blocks**, or **transition lists**. A sink writes
  them into the store.
- The device runs on its own thread and hands its blocks over a bounded queue to the capture's
  **intake**, which has a thread too, owns the capture's store and writes them into it
  ([ADR 0024](adr/0024-the-intake-owns-a-running-captures-store.md)). The bound (64 MiB of data in flight,
  not a count of messages) holds memory steady: a device faster than the intake waits.
- **No command holds up the intake**: it never needs the engine's lock. The engine gets a view of the store at most
  every 20 ms and the rest as messages in order (begun, notes, trigger, gaps, failed, a limit reached,
  the capture is done, the device is done), and takes both in when it polls: before every command, and 2 ms after the last poll while a capture
  runs. The capture is in the session from its first block, in the state `capturing`, so it can be
  drawn, measured and decoded while it grows. A command sees the capture as it was when it began.
- **Live decoders run in the poll**, 25 ms at a time so that commands get their turn. Decoders slower than
  the capture fall behind it without costing samples and read what they missed back from the store.
  One added while the capture runs starts at its beginning: `decoder.add` answers after a tenth of a second
  with what is decoded by then, and each decoder goes on from where it is (`decodedTo`).
  In a ring capture they hold back the part they have yet to read, up to as much again as is kept. Further behind they stop with a note, and
  the part kept is decoded when the capture ends.
- When the capture ends the engine gets the store back and finishes it. `capture.stop` gives the decoders
  a tenth of a second for the rest. After that it answers: the capture has ended and can be saved, closed and
  changed, and its decoders read on with every poll. `decoding` on a decoder, on `decoder.frames` and on
  `search.run` says that more is to come, and `analog.export` waits for it. A file holds the decoders' settings, not
  what they decoded, so one saved meanwhile is decoded whole when it is opened. A ring capture is cut
  to what it keeps first; its decoders then begin again there.
- If the intake itself fails
  (an error of ours), the last view becomes the store, at most about half a second older, and the capture ends
  `aborted` with the reason.
- The intake's thread goes before other programs: in real time on macOS, with the highest normal priority on
  Windows (`logica-device`, `realtime::keep_up`). It is an ordinary thread while it uses the capture file, so it
  never waits for the disk in real time. Linux needs special rights for that, so nothing changes there.
- A delivery that completes no chunk does not wait for the chunk cache, which readers may use without a pause.
- `LOGICA_INTAKE=poll` takes data in between commands instead, as up to Logica 0.2: then a command longer than
  the 0.27 s that the queue holds at 250 MB/s makes the device wait. It stays for one release, in case
  the thread causes trouble.
- Our analyser's driver reads the link on the device thread and does the rest of the intake on
  three more, each with a queue bounded in bytes (`devices/fnirsi-dla/driver/src/capture/stages.rs`):
  framing (blocks and their checksums), decoding (blocks to runs; the samples of a plain block
  stay as they are) and feeding (runs and samples to each channel's edges, or its bits when the
  signal is busy, handed to the engine's sink, which is why `BlockSink` is `Send`). Framing takes
  256 KiB at once, or what came in 4 ms: a wake for each read of the link, 4 KiB on macOS, was the
  largest part of the intake's processor time (`docs/development/benchmarks.md`). A slow stage
  holds back the one before it and the reads of the link last; order, losses and drops are
  reported as on one thread, and a failure of any stage ends all of them and is reported once.
  On macOS 256 reads of one burst each wait at once (4 larger ones elsewhere), which holds about
  4 ms of the stream while that thread is held up on a busy computer; the system takes at most
  1,024. While a stream is read, that thread and `nusb`'s event thread are scheduled in real time
  on macOS (the time constraint policy of audio programs, `crates/device/src/realtime.rs`): with every
  core busy, asking for one more read took about 40 us instead of 3, too long for 61,000 of them a
  second. The class for user-interactive work did not help. Both threads go back to the standard
  policy when the reading ends. Windows and Linux have no such protection yet (#395), and the numbers
  are from one MacBook with an M5 (`docs/development/benchmarks.md`, "On a busy computer").
- **The capture guard** (ADR 0018) looks at most once a second while a capture runs: at the
  memory the engine counts for capture data (`CaptureStore::resident_bytes`, the cache, decoded
  frames, value series and gaps) and the free space on the working folder's disk. It warns once per
  capture and resource (a note and a `capture.limit` event with the time left at the current
  rate), and ends the capture past the end limit as a stop does, with `limit` naming the resource
  and the reason. Defaults: warn at half the machine's memory and end at three quarters; warn
  below 10 GB free and end below 5 GB. `LOGICA_GUARD` overrides them. While a command keeps the
  engine from looking for a second more, the capture's intake looks and ends it.
- **Decoded data has a limit of its own** (#403), so that no decoder ends the engine or costs the
  capture: everything decoded, of all captures together, takes at most a quarter of the machine's
  memory and at most 6 GB (`GuardConfig::decoded_end`; about 175 bytes a byte of an SPI bus). A
  decoder or analog channel that reaches it stops there with a note that says why; what it decoded
  stays, and the capture goes on. A packet that never ends (SPI
  with a chip select held active, a JTAG shift that goes on) is given out in parts, so its bytes
  appear while it runs and what a decoder keeps stays small (`crates/protocols/tests/endless.rs`
  holds every decoder to that). As a last resort a decode stops before the edges it keeps of one
  channel would pass 2^27. Frames,
  packets and points are lists of pieces (`crates/protocols/src/pieces.rs`), and a decoder gets the
  edges of a finished capture in batches too: the app's allocator refuses about 2 GB in one request
  and ends the process, and a `Vec` asks for twice its size each time it is full.
- **A ring capture** (`capture.start` with `keep: { seconds?, megabytes? }`, ADR 0018) keeps only
  its newest part: after the live decoders took in what arrived, the engine drops the oldest
  chunks beyond it, the frames and packets that began in them and the value-series pages no longer
  needed. When it ends, its decoders and analog channels are computed again from the kept part
  alone, so they say what the saved file says when it is opened (#230): a decode begins at the
  first sample kept, and a packet that lost its beginning is not shown as if it were whole. With
  `keep.wholePackets` (off by default, #378) each decoder begins at its first whole packet in the
  kept part instead (`starts.rs`), and the analog channels on the same bus with it; the summary's
  `decoders[].start` says where and why, and the samples before it stay as they are.
  `capture.wholePackets` switches it, also after the capture; one without a cut refuses it. Sample
  numbers count from the capture's start; the summary's `firstSample` says where
  the kept part begins. Every command that takes an optional range (detection and `summarize`,
  measurements, search, decoded frames, virtual analog values and their export, the picture)
  defaults to the kept part; a range that ends in the dropped part is refused with the reason, and
  one that starts before it is cut to start where the kept part begins, with a note where the
  answer has one. The waveform read draws the dropped part flat, as the window zooms out over it.
- Several devices can capture into one capture; a merger lines their data up
  ([development/drivers.md](development/drivers.md#several-devices-in-one-capture)).
- Every block carries its sample range. A capture that lost data, or cannot tell whether it did,
  says so in its notes, which the window and every MCP summary show.
- **A gap is known while the capture runs** (#508): a driver that can tell what its device lost says
  each gap when it finds it (`BlockSink::gap`), before the data that reaches past it, so that whoever
  reads the samples as they come knows which ones only hold the level before. Our analyser's driver
  does, for samples dropped in the analyser and for blocks lost on the way; FNIRSI's firmware gives no
  sign of a loss. The engine keeps the gaps with the capture (`gaps.rs`), of a ring capture those in
  the part it keeps, with a count for the whole capture; they take memory that the capture guard
  counts. In a capture of several devices they are the gaps of all of them, on the capture's clock;
  the merger says with each which channels it is on, and only the search for a
  trigger uses that. Nothing outside the engine shows them yet, and a file holds only the notes.
- Measured throughput is in [development/benchmarks.md](development/benchmarks.md). Packed-sample
  ingest is single-threaded. It takes the samples a block of 4096 at a time: one pass finds the
  channels that change in the block, and only their bits are gathered into words and stored as a
  bit block, so a channel that keeps its level costs nothing and a busy one costs the same
  however often it changes.

## Protocol engine

Each protocol is one module in `crates/protocols`: its settings, roles, knowledge texts, detector,
streaming decoder and signal generator. The behavioural reference is Signal Detective, an earlier
tool by the same author: its sample captures and answer keys are the acceptance tests
([development/testing.md](development/testing.md#fixtures)).

### Streaming decoders

Live capture needs incremental decoding, so every decoder is streaming; a whole-capture decode is
one stream, and there is no separate batch decoder.

- **Create** from a setup (sample rate, roles, settings, bound channels with their levels at the
  start, start sample), optionally resuming from a snapshot.
- **Push** an edge batch: the edges of the bound channels in time order, complete up to the batch's
  `end`.
- **Finish** at an end sample: no more data; emit anything pending.
- **Drain**: the frames and complete packets since the last drain, and the decode notes.
- **Snapshot**: the whole state as serialisable data (JSON), so a decode can resume later.

While a capture runs, each decoder on it keeps one streaming decoder that is pushed the edges that
arrived since the last poll, or a part of them when it is behind; when the capture ends it is finished at the end sample. A live decode
gives exactly the frames and packets of a decode of the finished capture.

A decoder buffers its channels' edges and runs a resumable loop. When it needs data that has not
arrived, it stops before emitting anything and runs again after the next push; edges it no longer
needs are released, so memory follows the decoder's look-ahead, not the capture length.

A decoder also says where a new one could start and read the same from there on: its **start
points**, for a ring capture that starts its decoders at whole packets (issue #378). A point is
where a packet begins (a word for I2S, a cycle for PWM, which have no packets) or, for UART and
SPI, only a byte in the middle of one. It is not always the packet's first edge: CAN wants 7
recessive bits before a frame, I2S the clock edge before word select changes, and JTAG is known only
where its port is in reset. A decoder keeps the first point of each kind in each chunk (2^24
samples), as a cut is always at a chunk's start, so an hour at 250 MS/s is about 54,000 chunks and
2 MB at most. Stacked decoders have none of their own; they start where the decoder below does.

Rules, each pinned by tests:

- A decoder that starts at a start point gives the frames and packets of the whole decode from
  there on, for valid, corrupted and random signals.
- Identical output for one batch, batches of 1 and 3 edges, and snapshot and restore between
  batches, for every generated example and the fixtures; identical output when a signal straddles
  sample 2^32.
- Decoders never truncate their output; paging belongs to the store of their output.
- SPI without chip select splits frames at clock pauses longer than 8 typical clock gaps; the
  typical gap is learned from the first 4,096 clock edges.
- A decode starts after a start-up artefact, with the levels just before it.

### Stacked decoders (ADR 0015)

A stacked decoder reads another decoder of the capture instead of channels: SPI flash commands
on an SPI decoder, the memory of an I2C EEPROM on an I2C decoder (both built in).

- It is a protocol in the registry with settings and knowledge texts, no roles, and the ids of
  the protocols it can sit on (`stacks_on`). A decoder's configuration names the decoder it reads
  (`input`).
- Its code is a **layer** (`protocols::stack`): it is handed one complete packet of the decoder
  below (a chip-select frame, an I2C transaction) with that packet's frames, and emits frames and
  packets of its own. What it emits for a packet depends only on that packet and what the layer
  remembers of earlier ones. So the rules above hold for a stack as a whole (identical output for
  any batching of the edges below, and for snapshot and restore), and they are pinned by the same
  tests.
- Its frames keep the channel of what they explain: a flash command under MOSI, the data read
  under MISO, with each byte's memory address in its detail.
- In the engine (`engine::stack`) it is fed from where it got to in the frames and packets the
  decoder below holds: whole for a finished capture, and after every poll while one runs, each
  decoder after the one it reads. A live decode gives what a decode of the finished capture gives.
- It follows the decoder below: a change of that decoder's roles or settings decodes it again in
  the same command, and undo brings both back. One that no longer fits (an SPI decoder set to
  16-bit words under a flash decoder) stays, empty, with a note that says why.
- A decoder that another one reads cannot be removed; the error names the one to remove first.
  A saved capture restores its stack from the bottom up.
- Nothing is invented: a command cut short, an answer on a line the decoder below does not have,
  or data sent on two or four lines at once is a frame that says why it is not decoded.
- **Recognition suggests, never adds.** A stacked protocol can say whether what a decoder decoded
  reads as it (`Protocol::recognise`), with the reason either way and the settings it read off
  the data. `decoder.stacks` lists the stacked protocols that can read a decoder, found ones
  first, each with that reason and the decoder of it that is there already; `decoder.add`
  returns the found ones for the decoder it added (`looksLike`). SPI flash is found when at
  least four in five transfers (and at least two) start with a command it knows and have the
  bytes that command needs; an I2C EEPROM when a device from 0x50 to 0x57 answers, with the
  memory size set from the length of the address written right before a read. It looks at the
  first and the newest 2,500 packets and at most 64 frames of each, so that the answer takes as
  long for a long capture as for a short one; the reason says when that was not everything.

| Stacked decoder | Reads | Gives |
|---|---|---|
| I2C EEPROM (`i2c-eeprom`) | an I2C decoder | writes and reads of a 24-series EEPROM with the memory address of every byte; the address pointer carried from one transaction to the next, per chip; one or two address bytes and the address bits small chips keep in the device address, chosen by memory size; an EEPROM that does not answer while it stores a write is "busy", not a problem, and how long it was busy is noted; with a page size given, a write that wraps at the end of a page is a problem |
| SPI flash (`spi-flash`) | an SPI decoder with MOSI, 8-bit words | the command of each chip-select frame, its address, dummy bytes, the data read or programmed with its memory addresses, status bits, the JEDEC ID with maker and size; a program, erase or status write without write enable is a problem; follows 4-byte address mode |

### Detection

- Pipeline: measure channels → group them into buses → run every detector → choose the best
  non-overlapping explanation. Detectors trial-decode with the streaming decoders.
- Channels go into one bus when they are busy at the same moments, when their edges line up with a
  clock, or when a line frames a clock's bursts like a chip select: the clock stands still while the
  line rests and runs in every frame, clearly more often than chance would have it. The last needs no
  long pauses. A line that repeats evenly must hold the bursts closely, because a PWM on the same
  timer also meets them at the same place every time. A looser one is only taken as the chip select
  when the clock's bus would otherwise be called JTAG, SPI without a chip select, or a PWM. SPI whose
  chip select is not in the capture cannot be told from JTAG for certain; both are listed.
- Runs on a window, so it stays fast on huge captures: from the end of a start-up artefact, at
  most 2^26 samples, ending earlier after 2^20 edges on any one channel; the analysis says so in a
  note when the window is shorter than the capture.
- Available for any time range, so an agent can ask "what is happening between 2.1 s and 2.3 s?".
- Every detector explains its choice in plain language with its confidence, and says what it
  ruled out and why.

### Custom protocols

Custom JSON protocols (pulse-code protocols and presets) are data, not code, so sharing them is
safe. The built-in 1-Wire, DHT, WS2812, NEC infrared and DMX512 protocols are such data files
themselves (`crates/protocols/data/`), loaded through the same validation as a person's own.
There are no code plugins, and sigrok's Python decoders are not run (ADR 0009).

### Virtual analog channels (ADR 0010)

A virtual analog channel turns digital data back into the quantity it stands for. A **source**
emits points; the shared **scaling** in `core` turns them into values.

- **Points.** A sample index and either a fraction of full scale (with the raw code where there is
  one) or a measured quantity with a unit (`Hz`, `s`). A source never scales.
- **Sources are streaming decoders** with the lifecycle above (`protocols::analog`). The batching
  and snapshot rules apply to them unchanged. A new source implements `Source` and joins the list;
  nothing else changes.
- **Scaling.** Fraction: `low + fraction × (high − low) + offset`. Measured quantity:
  `quantity × gain + offset`. A code of N bits is a fraction of 2^N, unsigned or two's complement.

| Source | Reads | Sample time |
|---|---|---|
| Serial ADC (`spi-adc`, `i2c-adc`) | packets of an SPI or I2C decoder that it runs inside itself: a bit field of the transfer, with an optional match filter for multiplexed inputs; for I2C the register pointer last written | the start of the transfer |
| Parallel bus | up to 16 channels, one per bit; latched on a clock or strobe edge with an optional enable line, or once every bit has stayed put for a settle time | the latch edge, or the start of the stable word |
| PWM | one channel: duty, frequency, period or the width of the active pulse | the start of each period |
| PDM / sigma-delta | a data and a clock channel; sinc³ CIC decimation ratio 2 to 1024 | the clock edge that completes each value |
| Math | other virtual channels and a typed JSON expression (`add`, `sub`, `mul`, `div`, `min`, `max`, `abs`, `neg`), combined by sample and hold; computed by the engine (`crates/engine/src/math.rs`) | whenever an input has a new value |

- **Presets.** ADCs are described as data (`crates/protocols/data/adc/presets.json`): MCP3201,
  MCP3208 (8 inputs), ADS1115 and ADC0804. A preset fills the source's settings and the scaling.
- **Reading from a decoder.** A channel can read from an SPI, I2C or PWM decoder of the capture and
  follows it when the decoder changes, as part of that command and its undo.
- **Nothing is invented.** A point that cannot be made is left out and a problem covers the
  stretch, with a message that says why ("The SPI transfer has 8 bits; the sample needs bits 3 to
  14"). A PWM line without an edge for more than two periods reads 0 % or 100 %.
- **Detection suggests, never creates:** a PWM whose duty varies is offered as a PWM level.

### Search

Queries are a **typed JSON structure** defined in the command API contract, not a text grammar.
They search edges, decoded content ("I2C NACK", "frames with problems") and virtual analog values
(crossings of a level, stretches above, below or between levels). The engine and the MCP `search`
tool take the same structure:

```json
{ "all": [
    { "decoded": { "decoder": "i2c-1", "kind": "ack", "value": "nack" } },
    { "within": { "from": 0.1, "to": 0.5, "unit": "s" } } ] }
```

### Signal generators

Every protocol has a generator that produces its example signal (`crates/protocols/src/synth.rs`),
used by the synthetic device, the virtual analyser and the tests. A generated example always
extends to its last edge.

### Not built

Named in earlier plans and not in the code: stacked decoders other than the ones in the table
above (Modbus RTU, NMEA, AT commands), register maps
for chips, software and protocol triggers, comparing captures, and exporting captures to `.sr`,
VCD or CSV. They are not promised by this document.

## The check for new DLA firmware

The main process, not the engine, asks GitHub for DLA firmware releases (ADR 0025): the engine has
no HTTP client, and agents have no use for it, so MCP and the CLI get nothing.
`apps/desktop/src/main/releases.ts` decides what may be used and `updatecheck.ts` when to ask; the
window is told the version, the changelog section and which models have a package, over
`logica:releases`. The request is the list of releases, the newest description and its signature,
with `Logica` as user agent; nothing about the person or the analyser. The last answer is kept in
the data folder (`firmware/releases.json`) and its signature is checked again at every start.

A package is downloaded only when the person asks, into the same folder, and only when its size and
SHA-256 are the signed ones. The window asks the engine to read it by name
(`logica:downloaded-firmware/<name>`); the engine process hashes the file again and replaces the
name with the path (`src/main/downloaded.ts`). Installing is `firmware.update` as for a chosen
file, confirmed by the person (ADR 0016).

## Electron security baseline

For the window (`apps/desktop/src/main`):

- `contextIsolation: true`, `sandbox: true`, `nodeIntegration: false` for every window.
- The preload exposes one object: the typed command API client, an event subscription, and the
  few window services (native dialogs, the path of a dropped file, the platform). No
  `ipcRenderer`, no file system, no shell.
- Strict Content Security Policy; the renderer loads only packaged files through a custom `app://`
  protocol, never remote content. Navigation and `window.open` are blocked.
- Paths the person picks in native dialogs are passed to the engine as command inputs; the engine
  checks them like any other input.

## Technology choices

| Concern | Choice | Reason |
|---|---|---|
| Engine | Rust (stable, edition 2024, pinned in `rust-toolchain.toml`), one Cargo workspace | Predictable memory and no garbage-collection pauses during live capture; a single small binary for the command line and headless MCP (ADR 0002) |
| Window | Electron, React, TypeScript (strict) | Mature, accessible UI with predictable Chromium rendering everywhere; Playwright can test it (ADR 0002) |
| Engine in the app | Node-API module (`napi`) in a `utilityProcess` | ABI-stable native module |
| UI | Headless primitives, own design tokens and CSS, Zustand | Accessible keyboard behaviour without imposing a look (ADR 0013) |
| USB | nusb | MIT, pure Rust, no C library (ADR 0011) |
| MCP | `rmcp`, the official Rust SDK, on `tokio` and `hyper` | Follows the specification as it changes |
| Contract | `schemars` for the JSON Schema of the command API | One definition for Rust and TypeScript |
| Storage | `crc32fast`, `miniz_oxide`; an own ZIP reader and PNG writer | Few, permissive dependencies |
| Tests | `cargo test`; own benchmark harness | |

Every dependency is permissive (ADR 0009) and is added with a sentence saying why.
