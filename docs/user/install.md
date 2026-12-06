# Install

> Logica has no release yet, and the desktop window is being redesigned and is not part of the
> build today. Until the first release (0.1.0), Logica is built from source and used through the
> `logica` command line and through MCP.

## Build from source

You need [Rust](https://rustup.rs) through rustup.

```sh
git clone https://github.com/felix-homelab/logica.git
cd logica
rustup toolchain install          # the Rust version pinned in rust-toolchain.toml
cargo build --release -p logica-cli
```

The command is then `target/release/logica` (`logica.exe` on Windows). Put it on your PATH, or
call it by its full path.

```sh
logica version
logica inspect some-capture.sr
```

## Set up your analyser

The FNIRSI DLA needs one step on Windows (the WinUSB driver) and one on Linux (a udev rule):
[set up the DLA](../../devices/fnirsi-dla/README.md#set-up).

Logica does **not** update the analyser's firmware. The official package, the FPGA/board facts and
the update risks are in the [device documentation](../../devices/fnirsi-dla/docs/FIRMWARE.md); a
public report says DLA_Logic 1.0.4 bricked a DLA-16 during an update. Do not update a device you
cannot recover. What can be read from the device, and how, is in the
[dumping guide](../../devices/fnirsi-dla/docs/DUMPING.md).

No hardware? The [virtual analyser](../../devices/virtual/analyser/README.md) gives you signals to
capture.

## Connect an agent

[MCP](mcp.md) says how to add Logica to Claude Code or another agent.

## When releases exist

Each release will have, on the
[Releases page](https://github.com/felix-homelab/logica/releases): an installer for Windows, an
AppImage for Linux and a disk image for macOS, the standalone `logica` command for each system,
and `SHA256SUMS` to check the downloads.

The installers will not be code-signed, so your system asks once whether you trust them:

- **Windows:** when SmartScreen says "Windows protected your PC", choose **More info** →
  **Run anyway**.
- **macOS:** open the app once, then allow it under **System Settings** → **Privacy & Security** →
  **Open Anyway**. macOS does not update the app by itself; download new releases yourself.
- **Linux:** make the AppImage executable (`chmod +x Logica-*.AppImage`) and start it.

The app updates itself on Windows and Linux.

## Where Logica keeps its data

Working captures, the lock file that lets `logica mcp` find a running engine, and logs are in the
data folder: the app's user-data folder named `Logica`. Set `LOGICA_DATA_DIR` to use another
folder.
