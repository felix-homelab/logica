# ADR 0016: Logica updates the firmware of an analyser through our bootloader

Status: accepted (December 2026)

[ADR 0025](0025-dla-firmware-has-releases-of-its-own.md), accepted 2026-12-27, decides more than this record, and is not built yet:
Logica may download our firmware package, and replacing the bootloader gets a warning screen of its
own and needs a signed image.

[ADR 0019](0019-standalone-start-and-updates.md), accepted 2026-12-24, is in force and
changes two things this record first said. An analyser in the bootloader can be asked its model:
that is built, and the text below is amended. The file is no longer only FNIRSI's: the driver
takes our package with both images, and the app offers the one a build carries (none does yet).

Added on 2026-12-29 (#454): a package for a model our firmware has never run on, today the
DLA-16 Plus, is written only after the person has ticked in the dialog that they know. The engine
refuses it without (`confirmed` of `firmware.update`), and an agent cannot give it. The app tells
nobody with a DLA-16 Plus about new firmware by itself until one owner has reported that it works
there (`TOLD_BY_ITSELF` in the app's `firmwareoffer.ts`).

Changed on 2026-12-31: owners of a DLA-16 Plus are told like those of a DLA-32 Plus, and the app
carries no package any more (ADR 0025).

## Context
`firmware/bootloader/` is our own bootloader for the DLA's CH569. It starts only an application
that matches a commit record, and waits on USB for an update otherwise
(`firmware/bootloader/DESIGN.md`). On 2026-12-09 the maintainer installed it on a DLA-32 Plus
through the chip's factory bootloader. That erased FNIRSI's application, so the analyser now
waits in our bootloader until an application is written through it. Until now that could only be
done with a command-line example of the driver crate (`dla_boot`).

An analyser in that state has the same USB ID as one that works, and before this decision Logica
did not list it at all: it looked like no analyser was connected.

Writing firmware is the most consequential thing Logica can do to a device. Earlier documents
said Logica does not flash firmware, because FNIRSI's own update protocol has no known check and
no known way back. Our bootloader changes both: every write is read back and compared, nothing
is started that was not committed whole, and an update that stops can be run again.

## Decision
- **Logica updates only through our own bootloader.** It never sends an update to FNIRSI's
  bootloader, and it does not install our bootloader on an analyser that has FNIRSI's. The
  driver identifies our bootloader (its answers to `0x81` and `0xC0`) before any command that
  changes flash.
- **A working analyser is sent into its bootloader first** (`DeviceInfo::updatable`): the boot
  selection "stay" and a restart, the two commands FNIRSI's own updater uses. That happens when
  the update starts, not when the file is read. If the bootloader that answers is not ours,
  nothing is written and the analyser is sent back into its firmware.
- **Our bootloader can be replaced by a newer one of ours** (added the same month): the file is
  then a bootloader image, recognised by our mark. The bootloader replaces itself (`0xC5`) from
  a copy that was written to a spare sector and checked there; the host refuses an image whose
  configuration word is set, since that could change the chip's memory split or boot pin. This
  is the one update that is not safe against a power cut: for a moment there is no bootloader,
  and the way back is the case open. The dialog says so before it starts.
- **Such an analyser is listed, as a device that cannot capture.** `DeviceInfo` has `waiting`: a
  sentence that says why. It has no channels and no rates, `device.connect` refuses it with that
  sentence, and the window offers "Update firmware…" in its place.
- **Updating is a command first (ADR 0001):** `firmware.inspect` reads a firmware file, compares
  it with the device and says what an update would write, changing nothing; `firmware.update`
  writes what differs, checks it, commits it and starts it, and reports with `firmware.progress`
  events. A driver offers this through `VirtualDriver::firmware` and the `FirmwareUpdate` trait
  of `logica-device`; a driver that does not, refuses with the reason.
- **A new safety class, `firmware`, and it is the person's alone.** The engine refuses every
  actor but the person, for both commands, whatever the client; MCP refuses them before the
  engine is asked. There is no flag that lifts this, unlike `--allow-outputs`: a windowless
  engine has only agents. "Stop agent actions" covers the class like the other hardware classes.
  The commands need the device lease and refuse a device that is connected for capturing.
- **The confirmation is the dialog.** The window shows what the file holds and what will be
  written before anything is, and the button that starts says what it does. While firmware is
  written the dialog cannot be closed. MCP elicitation is not used (as for outputs).
- **The file is FNIRSI's own firmware file, chosen by the person.** Logica does not ship,
  download or redistribute vendor firmware. The driver reads the file's header, refuses a file
  that is something else, and writes an image only when the device does not hold exactly it
  already (compared by CRC-32 through the bootloader). So the FPGA image, which survives the
  installation of the bootloader, is normally not written at all. (Amended for #240: the driver
  also takes a package of our own firmware and FPGA design, `devices/fnirsi-dla/docs/package.md`,
  and refuses one that is for another model before it writes.)
- **Not undoable.** The command is recorded in the history with what it did; its undo says that
  another file must be installed instead.

## Consequences
- A firmware file does not say which model it is for. An analyser in the bootloader can be asked
  which model it is (amended for #240; before that it was thought that it could not): the check
  command gives the CRC-32 of the four bytes of the factory block that hold the model, and over
  four bytes the sum can be run backwards. When the FPGA image has to be written the dialog names
  the model and says that the file must be the one for it. The wrong one leaves an analyser that
  cannot capture but still reaches the bootloader, so the right file can be installed afterwards.
  An analyser whose factory block holds neither model, or cannot be read, gets no firmware
  file, with the reason: a model is never guessed. A bootloader image is for both.
- `firmware.update` runs inside the command and holds the engine for as long as it takes (about
  a second for the application over USB 2; the FPGA image takes longer). Events still reach the
  window, because they are forwarded outside the engine's lock. A cancel is deliberately not
  offered: a stopped update is safe, but nothing is gained by offering it.
- The engine reads the file from a path, as `file.open` does. It refuses files larger than the
  driver's firmware files can be before reading them (`VirtualDriver::most_firmware_bytes`, 64 MiB
  unless the driver says less).
- Tests need a device that waits for firmware without hardware: `logica-synthetic` has a pretend
  one (`waiting.rs`), which the app's engine offers when `LOGICA_TEST_FIRMWARE_DEVICE` is set.
  The DLA's update logic is tested against the bootloader's own command code on its simulated
  flash.
- Installing the bootloader for the first time stays outside Logica: it needs the chip's factory bootloader
  and WCH's tool, erases FNIRSI's bootloader for good, and is the maintainer's own decision
  (`firmware/bootloader/README.md`).
- A working analyser cannot be compared with a file before it is in its bootloader, so for it
  the dialog shows what the file holds and says that only what differs will be written.
