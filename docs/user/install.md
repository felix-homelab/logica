# Install

## Download a release

Each release has, on the
[Releases page](https://github.com/felix-homelab/logica/releases/latest): an installer for
Windows (x64), an AppImage for Linux (x64) and a disk image for macOS (Apple silicon), the
standalone `logica` command for each system, and `SHA256SUMS` to check the downloads.

The installers carry no certificate that says who made them, so your system asks once whether you
trust them:

- **Windows:** when SmartScreen says "Windows protected your PC", choose **More info** →
  **Run anyway**.
- **macOS:** move Logica to Applications and open it once. When macOS says it could not verify
  Logica, allow it under **System Settings** → **Privacy & Security** → **Open Anyway**. When it
  says that Logica is damaged, see [below](#macos-says-that-logica-is-damaged). macOS does not
  update the app by itself; download new releases yourself (Logica 0.5.0 and later say when there
  is a newer one).
- **Linux:** make the AppImage executable (`chmod +x Logica-*.AppImage`) and start it.

The app updates itself on Windows and Linux.

### macOS says that Logica is damaged

macOS may say this about Logica 0.3.0 and earlier. The download is not damaged; the app is just
not signed in the way macOS expects, and **Open Anyway** may not be offered. If in doubt, compare
the file with `SHA256SUMS` from the same release:

```sh
shasum -a 256 ~/Downloads/Logica-0.3.0-arm64.dmg
```

When the two match, move Logica to Applications, run this in Terminal, and open Logica:

```sh
xattr -dr com.apple.quarantine /Applications/Logica.app
```

This takes the "downloaded from the internet" mark away from this app only. Later releases are
signed so that they should not need it; Logica removes none of them. If a later one is called damaged, download it again, and
[open an issue](https://github.com/felix-homelab/logica/issues) if that does not help.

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
[Logica's own firmware](dla-firmware.md). The official package, the FPGA/board facts and
the update risks are in the [device documentation](../../devices/fnirsi-dla/docs/FIRMWARE.md); a
public report says DLA_Logic 1.0.4 bricked a DLA-16 during an update. Do not update a device you
cannot recover. What can be read from the device, and how, is in the
[dumping guide](../../devices/fnirsi-dla/docs/DUMPING.md).

No hardware? The [virtual analyser](../../devices/virtual/analyser/README.md) gives you signals to
capture.

## Connect an agent

[MCP](mcp.md) says how to add Logica to Claude Code or another agent.

## What Logica asks over the network

With **Check for updates** switched on (Settings), Logica asks GitHub Releases for a newer version
of itself (Windows and the Linux AppImage, at start, where it then updates itself). From version
0.5.0 it also asks for newer DLA firmware and, on macOS and other Linux builds, for a newer Logica
to tell you about (at start and once a day). The requests carry nothing about you or your analyser; GitHub
sees what any web request shows, such as your internet address. Switched off, nothing is asked.

## Where Logica keeps its data

Working captures, the lock file that lets `logica mcp` find a running engine, and logs are in the
data folder: the app's user-data folder named `Logica`. A capture that was running when you quit
Logica is kept in `captures/kept` there and listed under Recent; delete the file when you do not
need it. Set `LOGICA_DATA_DIR` to use another
folder.
