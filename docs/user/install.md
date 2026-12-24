# Install

## Download a release

Each release has, on the
[Releases page](https://github.com/felix-homelab/logica/releases/latest): an installer for
Windows (x64), an AppImage for Linux (x64) and a disk image for macOS (Apple silicon), the
standalone `logica` command for each system, and `SHA256SUMS` to check the downloads.

The installers are not code-signed, so your system asks once whether you trust them:

- **Windows:** when SmartScreen says "Windows protected your PC", choose **More info** →
  **Run anyway**.
- **macOS:** open the app once, then allow it under **System Settings** → **Privacy & Security** →
  **Open Anyway**. macOS does not update the app by itself; download new releases yourself.
- **Linux:** make the AppImage executable (`chmod +x Logica-*.AppImage`) and start it.

The app updates itself on Windows and Linux.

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

The FNIRSI DLA needs one step on Windows (the WinUSB driver) and one on Linux (a udev rule);
on macOS nothing has to be installed:
[set up the DLA](../../devices/fnirsi-dla/README.md#set-up).

Capturing needs no change to the analyser's firmware. Logica writes firmware only to an analyser
that has Logica's own bootloader, when you confirm it in the app; see
[Logica's own firmware](dla-firmware.md) (experimental). The official package, the FPGA/board facts and
the update risks are in the [device documentation](../../devices/fnirsi-dla/docs/FIRMWARE.md); a
public report says DLA_Logic 1.0.4 bricked a DLA-16 during an update. Do not update a device you
cannot recover. What can be read from the device, and how, is in the
[dumping guide](../../devices/fnirsi-dla/docs/DUMPING.md).

No hardware? The [virtual analyser](../../devices/virtual/analyser/README.md) gives you signals to
capture.

## Connect an agent

[MCP](mcp.md) says how to add Logica to Claude Code or another agent.

## Where Logica keeps its data

Working captures, the lock file that lets `logica mcp` find a running engine, and logs are in the
data folder: the app's user-data folder named `Logica`. Set `LOGICA_DATA_DIR` to use another
folder.
