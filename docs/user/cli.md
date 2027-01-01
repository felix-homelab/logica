# Command line

`logica` is one small program (`crates/cli`). Its file tools run the engine inside it, so they
need neither the app nor Node.

```sh
logica inspect capture.sr            # what a capture holds
logica convert capture.vcd out.lacap # any format Logica reads to .lacap
logica open out.lacap                # open it in the app
logica mcp --headless                # MCP over stdio for an agent
```

## `logica inspect <file>`

What a capture holds: source, length, sample rate, channels, saved decoders and markers, notes.
Works on every format Logica opens ([file formats](../formats/README.md)).

| Option | |
|---|---|
| `--json` | The same as JSON: the capture summary of the command API |
| `--index` | The index of a `.lacap` file as stored, without opening the capture; says on stderr when the file ends in an interrupted save |

`--json` and `--index` cannot be combined.

## `logica convert <in> <out>`

Converts a capture (`.lacap`, FNIRSI `.demo`, sigrok `.sr`, VCD) to `.lacap`. An existing `<out>`
is replaced only with `--force`; a folder never is. The output is written under a working name beside
it and moved into place when whole, so a failed conversion (a damaged input, a full disk, a folder
that cannot be written) leaves no half-written file and keeps an existing `<out>` as it was.
Converting to other formats does not exist yet.

## `logica open <file>`

Hands a capture to the app, as a double-click does, and starts the app if it is not running. It
needs the app ([install](install.md)), started at least once so that `logica` knows where it is.

## `logica mcp`

Speaks MCP on stdin and stdout for an agent ([MCP](mcp.md)).

| Option | |
|---|---|
| (none) | Relays to the running app or engine; with none running, starts the app minimised |
| `--headless` | Becomes an engine without a window instead (also chosen without a display), which later `logica mcp` processes share. Use this where the app is not installed |
| `--allow-outputs` | Lets that windowless engine take `output` commands. An agent still cannot switch a hardware output ([MCP](mcp.md#security)) |

When its agent leaves, or on Ctrl-C, SIGTERM or SIGHUP (its terminal closed), a headless engine stops its captures and closes
the analysers with their outputs off; its captures are not kept.

For Claude Code: `claude mcp add logica -- logica mcp --headless`.

## `logica help`, `logica version`

`logica help`, `logica --help` and `logica <command> --help` print the same overview of all commands.

`logica version` prints the version of `logica` and of its command API.

## Exit codes

| Code | Meaning |
|---|---|
| 0 | Done |
| 1 | The command failed; the message says why |
| 2 | The command line is wrong: an unknown option or command, a missing or extra file |

Every subcommand uses the same codes. The message is one sentence on stderr that starts with
`logica: `; stdout holds only the result and stays empty on failure. When the reader of stdout goes
away (`logica inspect x | head -1`), the command stops without a panic.

## Environment

| Variable | Meaning |
|---|---|
| `LOGICA_DATA_DIR` | The data folder (working files, the lock file) instead of the default |
| `LOGICA_USB=0` | Do not look for USB analysers |
| `LOGICA_GUARD` | The capture guard's limits in bytes, any of `memory-warn=…,memory-end=…,decoded-end=…,disk-warn=…,disk-end=…`; defaults: half and three quarters of the machine's memory, a quarter of it (at most 6 GB) for decoded data, 10 GB and 5 GB free on the working folder's disk |
| `LOGICA_INTAKE` | `poll`: take a running capture's data in between commands, as up to Logica 0.2, instead of on a thread of its own. Only for this release, if the thread causes trouble |
| `LOGICA_VLA` | Where to look for virtual analysers: comma-separated `host:port`; default `127.0.0.1:7171` to `7174` |

The subcommands, flags, JSON output and exit codes are a stable interface
([RELEASING.md](../../RELEASING.md#versioning)).
