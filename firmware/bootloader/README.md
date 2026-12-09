# The bootloader

**Not for installing. It has never run on a device.** This is the bootloader for the analyser's
CH569, in Rust, being built on the computer step by step after [DESIGN.md](DESIGN.md). It
started on 2026-12-09 as a trial of whether a Rust bootloader fits the 4 KiB the board's flash
layout leaves for it ([bootloader-research.md](../bootloader-research.md)).

## Where it stands

Built with the pinned toolchain (Rust 1.100.0) for `riscv32imac-unknown-none-elf`:

| Step | What it added | Image | Left of 4,096 |
|---|---|---|---|
| The size trial | start-up, start decision, USB 2 device, code flash, an image update with the first word last | 3,000 | 1,096 |
| 1 and 2 of the design | commit records, the CRC check at every start, the plain flash commands; the image update of the trial is gone | 3,620 | 476 |
| 3 | the FPGA image flash (U38) as a second memory | 4,036 | 60 |
| Size work | one routine for erase and program of the code flash, command arguments read once, a `memset` of our own | 3,744 | 352 |
| 4 and 5 | Microsoft OS 2.0 descriptors; replacing the bootloader; the command code kept out of line | **4,044** | **52** |

**Everything the design lists fits, except the serial number**, which is not built: where the
chip keeps its unique ID is a fact nobody has written down ([DESIGN.md](DESIGN.md#usb)). 52
bytes are left, so anything further has to be paid for by taking something out.

Two things about size that were not obvious: the compiler's choice to inline every command into
`main` cost about 270 bytes (three `#[inline(never)]` in `src/commands.rs` undo it), and
collecting a new bootloader in RAM cost about 250 bytes more than reading it from a spare
sector of the flash, which is why it is done that way.

For comparison, the open firmware project's bootloader for the same board (C, built locally from
its MIT source with xPack GCC 15.2.0 and its own flags) is 3,724 bytes. It writes the FPGA image,
has no check of the application and replaces itself through a separate application. The two do different things, so the numbers are not a
comparison of Rust and C. [COMPARISON.md](COMPARISON.md) sets FNIRSI's bootloader, the open
project's and this one side by side.

## What it does today

- **Starts the application only if it is the one that was committed.** A commit record holds the
  application's length and CRC-32; at every start the bootloader sums the flash and compares.
  One changed bit, or an update that stopped anywhere, and it waits for the host instead.
- **Says why it waits:** the watchdog reset the application, our firmware asked (a mark in the
  byte that survives a reset), FNIRSI's application asked (the boot selection byte), nothing is
  committed, the application is damaged, or the record says the FPGA image is not whole.
- **Runs FNIRSI's application unchanged:** the layout, the boot selection byte and the commands
  `0x81`, `0x89` and `0x90` are the ones it expects. Its record is made when it is installed.
- **Plain flash commands with no state**, for the code flash and for U38, the flash with the
  FPGA image: erase a sector, program up to a page, the CRC-32 of a range, commit. They can come in any order; the check at start is what makes an update safe.
- **Reads back everything it programs** and compares its CRC-32 with that of the data.
- **Commits only what is there:** the bootloader sums the application itself before it writes a
  record.
- **Keeps to its part of the code flash:** erase and program reach the application's range
  only, the records are written only by commit, the settings only by the boot selection, its own
  sector only by the replace command, and the factory block never. All of U38 can be written.
- **An FPGA update that stops is seen at the next start:** the host commits "FPGA image not
  whole" before it writes U38 and "whole" after it has checked it; in between the bootloader
  waits and says why.
- **Replaces itself** (`0xC5`): the host programs the new bootloader into the last sector of the
  application's part (`0x63000`) with the ordinary commands; the bootloader checks its CRC-32
  and its mark there, then erases its own sector and programs it from the end, the first page
  last. What a power cut does then is under "What is not verified".
- **Windows binds WinUSB by itself:** USB 2.01, a BOS descriptor and Microsoft OS 2.0
  descriptors with the compatible ID `WINUSB`.
- **Has no command that reads flash contents out**, only their CRC.
- **Can start the watchdog** before an application whose record asks for it.
- **USB 2 high speed**, polled, `1a86:5537` for now, commands out on `0x02`, 64-byte replies in
  on `0x82`.
- Places the chip's configuration word (`0xF7F9BF11`, "not set") at `0x14` on purpose, and the
  mark `LGCA` at `0x04`.
- **Has no path that panics.** A panic left after optimisation fails the link.

The commands and their bytes are in the head of `src/commands.rs`.

## How it is built

```
src/lib.rs       the Hardware trait: the two flash memories, reset cause, the reset-surviving byte, watchdog, reset
src/layout.rs    where things are in the code flash, and the size of U38
src/flash.rs     erase and program with their bounds and read-back; CRC-32
src/record.rs    the commit records
src/boot.rs      the start decision
src/commands.rs  the commands
src/usb.rs       descriptors, the standard control requests and the one vendor request
src/sim.rs       both flashes on the computer, with a power cut at any write, for the tests
src/main.rs      the image: start decision, command loop, panic handler   (chip only)
src/start.rs     the first bytes of the image and the code before main    (chip only)
src/ch569.rs     registers, clock, reset, watchdog, code flash            (chip only)
src/u38.rs       the FPGA image flash on SPI0                             (chip only)
src/usb2.rs      the USB 2 device registers                               (chip only)
bootloader.ld    the linker script; one byte over 4,096 fails the build
```

Everything that decides something is in the library and does not touch a register; the tests
run it on the computer (`cargo test -p logica-dla-bootloader`). Among them: an update with the
power cut after every single erase and program, after which the device must start the old
application, start the new one or wait, and a repeated update must succeed; the same for an
FPGA update; and a replacement of the bootloader cut at every write. The program is
built for the chip only and is empty on the computer, so the workspace builds and tests as
before.

```
cargo build -p logica-dla-bootloader --profile firmware --target riscv32imac-unknown-none-elf
node scripts/firmware-image.mjs target/riscv32imac-unknown-none-elf/firmware/logica-dla-bootloader --limit 4096 --symbols
```

The `firmware` profile (in the workspace's `Cargo.toml`) builds for size, as one unit and
without unwinding. The second line prints the size of the image and of each function; `--bin
<file>` writes the image as plain bytes. Another profile does not link: the panic check needs
the optimiser.

The crate has no dependencies.

## What is not verified

- **Nothing ran on a device.** The register sequences for the clock, the reset, the watchdog,
  the code flash and the USB 2 device follow the sources in [PROVENANCE.md](PROVENANCE.md), but
  the Rust code is new, and whether it enumerates, reads and writes flash correctly on the chip
  is unknown.
- **U38 is driven blind.** The pins, the SPI0 registers and the poll limits are the open
  project's; the bootloader does not read the part's ID, so a different or absent part shows
  only as a failed read-back.
- **A power cut while the bootloader replaces itself can leave the analyser without a
  bootloader of ours.** From the erase until the first page is programmed, sector 0 has no
  whole bootloader. What the chip does then (its factory bootloader, or nothing until SW4 is
  held) is not measured. The tests show only that the first page is written last.
- **The Microsoft OS 2.0 descriptors were not tried on Windows.** They carry the compatible ID
  only, no device interface GUID; whether our USB library opens the device without one is to be
  tried. The IDs are still `1a86:5537`, for which a WCH driver may already be installed.
- How long the check at start takes on the chip.
- The start-up code assumes that the chip needs nothing before the jump at address 0 and that
  interrupts are off or harmless until the application sets them up.
- A full-speed host is not handled: the descriptors are those of a high-speed device.
- CI does not build the image for the chip yet.

Installing a bootloader erases FNIRSI's, which cannot be backed up with the case closed
([bootloader-research.md](../bootloader-research.md#tested-on-hardware-2026-12-09)), and
offering one needs a decision record first. Do not flash this.
