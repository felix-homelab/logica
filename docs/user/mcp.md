# MCP server

The MCP server lets an AI agent use the analyser the way a person does: pick a device, capture,
look, decode, search, measure, and show the person what it found. It is a client of the command
API ([architecture](../architecture.md#the-command-api)), so an agent gets the same results as
any other client. The server is `crates/mcp`.

## Connect an agent

MCP is the only protocol into the engine from outside (ADR 0006).

**Without the window**, for example on a machine without the app or in CI:

```sh
claude mcp add logica -- /path/to/logica mcp --headless
```

Any MCP client that can start a stdio server works the same way. The first `logica mcp` becomes
the engine; later ones (a second agent) relay to it and share its session. That engine ends with
the agent that started it.

**With the app**, where you see every step (`claude mcp add logica -- /path/to/logica mcp`):

- **stdio**: `logica mcp` speaks MCP on stdin and stdout and relays to the running app's HTTP
  endpoint, found through the lock file. If the app is not running and a display is available, it
  starts the app minimised first, marked "started by an agent" (ADR 0007); it finds the app once
  that has been started for the first time. With `--headless`, or
  without a display (CI), it runs a windowless engine instead. The app keeps the computer awake
  while a capture is under way; the windowless engine does not.
- **Streamable HTTP**: the engine serves `http://127.0.0.1:<port>/mcp` while the app runs.
  Several agents can attach at once; all share the session with the window.
- **WSL with the app on Windows:** `claude mcp add logica -- /mnt/c/…/logica.exe mcp` (stdio
  through WSL interop).

The lock file is `logica.lock` in the data folder (`LOGICA_DATA_DIR` overrides the folder): JSON
with the process id, port, token, API version and whether a windowless engine wrote it. A lock
nobody answers for is stale and replaced.

Protocol versions: the server speaks MCP 2026-07-28, where requests are stateless and carry their
client information, and the earlier session-based versions (through the official Rust SDK,
`rmcp`). Either way, a client's name becomes its actor `agent:<name>`.

## Security

For a DLA with Logica's firmware, `device.list` and `device.connect` name in `heldInputs` the inputs
the analyser holds HIGH whatever is on their wires (or whose signal is above about 9 V): a capture's
HIGH there says nothing. The `device` tool's `check_inputs` looks again, and `reload` loads the FPGA
anew (about 3 s), which frees them only while their wires are off or LOW, and switches every output
off.

- The server binds to 127.0.0.1 only.
- HTTP requests need a random bearer token, made new at every engine start and stored in the lock
  file; the stdio relay reads it. The `Origin` and `Host` headers are checked (against DNS
  rebinding).
- Safety classes: `read` (analysis), `capture` (hardware inputs), `output` (drives pins, such as
  PWM).
- **Firmware is the person's alone** (safety class `firmware`): `firmware.inspect` and
  `firmware.update` are refused for every agent, with the reason, and no option lifts that. An agent
  cannot tick a firmware confirmation for the person either. An analyser that waits for firmware is in `device.list` with `waiting`, a sentence that says why
  it cannot capture; tell the person to update it in the app.
- **Outputs are the person's alone.** The engine refuses an agent that tries to switch a hardware
  output, with the reason; only the person in the app can, after a confirmation there. MCP
  elicitation is not used for this: it is answered in the agent's client, which may accept
  without a person. A headless engine has no one to ask and refuses `output` commands;
  `--allow-outputs` lifts that refusal of the headless engine, but not the rule that an agent
  cannot switch outputs.
- Hardware commands need the device lease (ADR 0008); a busy device returns who holds it.
- Every command is recorded with its actor; the person can undo agents' actions, and
  `session.pauseAgents` ("Stop agent actions") pauses their capture and output commands.
- Hard limits on tool output size; no tool returns unbounded raw sample data.

## Tools

A small, hand-designed set (ADR 0006): every tool definition costs context in every agent session,
and few task-shaped tools are chosen more reliably. Everything else is reachable through
`run_command`.

Every tool returns a compact text summary first (what an agent needs for its next step) and
structured content second. Times are given in seconds **and** as sample indices, so follow-up
calls are exact.

| Tool | Safety class | Does |
|---|---|---|
| `list_devices` | read | Connected and available devices: driver, model, state, lease holder, capabilities, setup hints for devices that need permission or a driver |
| `device` | capture | `connect` or `disconnect` a device; connecting takes the lease and returns its capabilities |
| `capture` | capture | `start` with the configuration inline (channels and names, sample rate, duration or sample count, threshold, buffer or stream mode, trigger); validates against capabilities and explains rejections. `wait: true` (default) blocks with progress notifications and can be cancelled. `stop` ends a running capture |
| `session` | read | Open captures and their state (samples so far, data-loss notes), decoders with problem counts, markers, the person's view, lease holders, recent activity |
| `open_file` | read | Import a file from a path on the machine running the engine ([formats](../formats/README.md)) |
| `save_capture` | read | Save as `.lacap` |
| `summarize` | read | Per-channel measurements, bus groups, detected protocols with confidence and evidence, virtual analog channels with their range and suggested ones, problems; for the whole capture or a time range, on every channel or only on the `channels` named (looked at as if the capture had no others); bounded length |
| `measure` | read | `stats` (frequency, period, duty, pulse widths, edge counts for a channel and range), `edges` (edges of chosen channels in a range, capped and paged), `between` (time between two edges), `analog` (minimum, maximum, time-weighted mean and RMS, peak to peak and value count of a virtual analog channel in a range) |
| `decoder` | read | `add` (protocol, roles, settings; or from a detection; a stacked protocol such as `spi-flash` takes `input`, the id of the decoder it reads, instead of roles; adding a decoder says which stacked protocols its data reads as and why, and `run_command` `decoder.stacks` asks that again), `update` (returns how the problem counts changed), `remove` |
| `get_decoded` | read | Packets or frames filtered by time range, kind, problem and text; paged. `explain: true` groups problems and explains likely causes |
| `search` | read | Query search over edges, decoded content and virtual analog values; hits with times |
| `render` | read | A PNG image of a time range with decoder rows, virtual analog channels and markers, for agents that can see images (rendered by the engine, works headless) |
| `show_user` | read | Point the person at something: a marker or range note, optionally moving their view there and posting a short message in the activity feed |
| `run_command` | per command | Any command of the command API by name (for example `history.undo`, `analysis.bytes`, `capture.close`, `analog.add`), validated by its contract; the command's own safety class and lease rules apply. The list is the resource `logica://commands` |

Tools change only deliberately (schema snapshot tests); a new capability first goes through
`run_command` and earns its own tool when agents need it often. Virtual analog channels are
created and changed with `run_command` (`analog.sources`, `analog.add`, `analog.update`,
`analog.remove`, `analog.values`, `analog.at`, `analog.stats`, `analog.export`). A tool with
several actions (`device`, `capture`, `measure`, `decoder`) has one object schema with an `action`
field, because agent APIs refuse a top-level `oneOf`.

There is no tool for outputs and none for comparing captures.

## Bad input and limits

An agent can send anything; the server answers every request, says what was wrong and why, and
changes nothing for a request it refuses.

- **Every line is checked before it is read as MCP** (stdio, and the stdio relay). A line that is
  not JSON, a message that is not a JSON-RPC 2.0 object, a request with a missing or mistyped
  `params` (a `tools/call` without a `name`, `arguments` that are not an object, a `resources/read`
  without a `uri`), JSON nested deeper than 128 levels, and a message over 32 MiB each get an error
  with the request's `id` and a sentence that says what to change. A method the server does not
  have is named in the error. A wrong notification has nobody to answer and is dropped.
- **Over HTTP the same check runs on every POST body**, with the status `400`. A `Content-Type` other
  than `application/json` is answered `415` and a body over 4 MiB `413`, each with a JSON-RPC error
  that says what to change; an unknown session id is `404` and says so. The server keeps answering
  after each of them.
- **Tool errors are sentences**: what was wrong, in which field (`` `roles.data` is wrong: … ``),
  and what is accepted. A wrong `action` says what was given and lists the actions. An error that
  would repeat a very long input (an id or path of thousands of characters) keeps its start and
  its end and says how much it left out (600 characters at most).
- **Limits**: a connection holds at most 256 `resources/subscribe` subscriptions (subscribing to
  the same URI again changes nothing); the undo history keeps 10,000 entries.
- **Safety classes `output` and `firmware` are unreachable**: no tool maps to such a command,
  `run_command` refuses them with the reason, with and without `--allow-outputs`.

`crates/mcp/tests/hardening.rs` holds the tests for this. It calls every tool the server lists (the
test list is the server's own, so a new tool without a test fails) and every command through
`run_command` with missing, mistyped, out-of-range, huge, unknown and deeply nested input, sends
malformed frames, and runs a long mixed loop of valid and invalid calls that counts what the
session holds through the API. The loop's length is `LOGICA_MCP_SOAK_ITERATIONS` (300 by
default); as a soak:

```sh
LOGICA_MCP_SOAK_ITERATIONS=1000000 cargo test -p logica-mcp --test hardening -- long_mixed --nocapture
```

`LOGICA_MCP_FUZZ_MESSAGES=1` with `--nocapture` prints every distinct rejection the fuzz saw, to
read them for clarity.

## Resources

- `logica://session`: devices, captures, decoders, leases.
- `logica://captures/{id}/summary`
- `logica://captures/{id}/decoders/{decoderId}/packets{?from,to,cursor}`
- `logica://protocols` and `logica://protocols/{id}`: the knowledge texts (what it is, how to
  confirm, settings, symptoms), so an agent can learn the domain from the tool itself.
- `logica://commands`: every command with its input schema, safety class and whether it is
  undoable.

A `capture` that is waited for and made no capture (the device could not start, or it was
cancelled before its first data) is an error that says nothing was recorded, and why.

A ring capture: give the capture tool's `start` a `keep` of `{ "seconds": 60 }` or
`{ "megabytes": 2000 }` (or both; the smaller wins) and it keeps only the newest part while it
runs, until stopped, without filling memory or disk. Its summary line says from which sample on
it is kept; sample numbers still count from its start. When it ends, its decoders read the kept part
again from its beginning, so they say the same as after saving and opening it: a packet cut at the
start is not shown whole, and the first bytes after the cut can be misread until the line rests.
With `"wholePackets": true` in `keep`, each decoder starts at its first whole packet in the kept
part instead. The samples before it are kept and still measured, and the decoder's `start` in the
session says where it begins, why, and whether that is certain: on a line without pauses it can only
be a whole byte. The command `capture.wholePackets` switches it later, also after the capture.

Subscriptions: `capture.done`, `capture.limit` (the capture guard's warning before memory or disk
run out, and its end of the capture) and `decoder.updated` notify subscribed clients. A capture the
guard ended has `limit` in its summary, with the resource and the reason; it is not a `failure`.
While the capture tool waits, the guard's warning arrives as a progress message.

## Prompts

- `diagnose-bus` (channels): capture, detect, decode, explain problems, mark them for the person.
- `verify-expected` (protocol, expected bytes or text): capture and compare against what the
  firmware should have sent, and report differences with times and markers.

## How the output is written for language models

- Lead with the answer: "I2C on CH4 (SDA) and CH5 (SCL), 400 kHz, 3 transactions, 0 errors."
- Bounded: summaries under about 2,000 tokens; lists paged with an explicit `nextCursor`.
- Units always spelled out; sample indices included for exact follow-up.
- Errors are instructions: "Sample rate 300 MS/s is not available with 20 channels; the maximum is
  250 MS/s. Use 16 channels or fewer for that rate, or lower the rate." / "The DLA-32 Plus is in use by the person; wait
  or ask them to hand it over."
- Deterministic ordering, so repeated calls are comparable.

## Things to ask

- "Open ~/captures/board.sr, find the buses, decode them and tell me what the microcontroller
  sends to the sensor."
- "Capture two seconds from the DLA-32 Plus on channels 0 to 3 at 10 MS/s, triggered on a falling
  edge on channel 0, and check that register 0x20 was written with 0x57."
- "The UART decode looks like garbage. Why?"
- "Show me the EEPROM read as a picture and mark it."
