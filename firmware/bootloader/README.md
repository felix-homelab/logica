# The bootloader

Installing it erases FNIRSI's bootloader for good. It runs on one DLA-32 Plus since 2026-12-09, where
the maintainer installed it ([On a device](#on-a-device)). This is the bootloader for the analyser's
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
| 4 and 5 | Microsoft OS 2.0 descriptors; replacing the bootloader; the command code kept out of line | 4,044 | 52 |
| Serial | a fixed serial number string, "1337", the same on every unit | 4,072 | 24 |
| Select gap | the flash U38 is given time between two commands (0.1.1) | **4,092** | **4** |

**Everything the design lists fits, except a serial number of each unit's own**, which is not
built: where the chip keeps its unique ID is a fact nobody has written down
([DESIGN.md](DESIGN.md#usb)). A fixed serial number, "1337", stands in for it, so that Windows
knows the analyser again on every USB port. 24 bytes are left, so anything further has to be
paid for by taking something out.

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
- **Offers Windows what it needs to bind WinUSB:** USB 2.01, a BOS descriptor and Microsoft
  OS 2.0 descriptors with the compatible ID `WINUSB`. On a computer that has WCH's driver
  installed this is not enough, and WinUSB has to be set by hand once
  ([What is not verified](#what-is-not-verified)).
- **Has no command that reads flash contents out**, only their CRC.
- **Can start the watchdog** before an application whose record asks for it.
- **USB 2 high speed**, polled, `1a86:5537` for now, commands out on `0x02`, 64-byte replies in
  on `0x82`.
- Places the chip's configuration word (`0xF7F9BF11`, "not set") at `0x14` on purpose, and the
  mark `LGCA` at `0x04`.
- **Has no path that panics.** A panic left after optimisation fails the link.

The commands and their bytes are in the head of `src/commands.rs`.

## Releases

The bootloader has a version of its own, apart from Logica's (ADR 0017), in this folder's
`Cargo.toml`; [CHANGELOG.md](CHANGELOG.md) says what each version holds, and
[RELEASING.md](../../RELEASING.md#bootloader-releases) how one is made. A release is a GitHub
release named "DLA bootloader X.Y.Z" with the image `logica-dla-bootloader-X.Y.Z.bin`.

| Version | Image | CRC-32 | SHA-256 |
|---|---|---|---|
| 0.1.0 | 4,072 bytes | `709548a2` | `d1e964348ae0f5e005296db140b5a2d21f7cb2f78f6a47c423ab78e2402d8012` |
| 0.1.1 | 4,092 bytes | `a2777cf7` | `faa8d760424c35ee39a5194d4edd42217409db4b076c25bad7bcc91f579d40e7` |

The image does not carry its version: there is no room for it. The CRC-32 is what the command
`0xC3` answers over the image's length from address 0, so it says which release an analyser
holds. Each is, byte for byte, the image that was put on the DLA-32 Plus: 0.1.0 on 2026-12-09,
0.1.1 on 2026-12-26 ([On a device](#on-a-device)). 0.1.0 cannot write U38; use 0.1.1. CI builds the image on every pull request and fails when it is
larger than 4,096 bytes.

## How it is built

```
src/lib.rs       the Hardware trait: the two flash memories, reset cause, the reset-surviving byte, watchdog, reset
src/layout.rs    where things are in the code flash, and the size of U38
src/flash.rs     erase and program with their bounds and read-back; CRC-32
src/record.rs    the commit records
src/boot.rs      the start decision
src/commands.rs  the commands
src/usb.rs       descriptors, the standard control requests and the one vendor request
src/sim.rs       both flashes on the computer, with a power cut at any write, for the tests (feature `sim`)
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

The crate has no dependencies. Its one feature, `sim`, makes `src/sim.rs` public so that the
host's tests (`devices/fnirsi-dla/driver`) can run the commands for real on the simulated
flashes; the chip image is built without it and is unchanged by it.

## The flasher

`devices/fnirsi-dla/driver/examples/dla_boot.rs` is a standalone tool for the host side of the
commands, built on the wire format in `devices/fnirsi-dla/protocol/src/boot.rs` and the update
logic in `devices/fnirsi-dla/driver/src/boot.rs`. Its reading commands (`describe`, `check`,
`verify`), `install` and `restart` have run against the DLA-32 Plus
([the firmware's installs](../application/README.md#on-a-device)). The same update logic runs in
the app's firmware update (ADR 0016, `devices/fnirsi-dla/driver/src/firmware.rs`), which has
also replaced the bootloader there ([On a device](#on-a-device)). `trial-sector`,
`rewrite-u38` and `hang` ran there on 2026-12-26; they are steps of
[first-flash-write.md](../../devices/fnirsi-dla/docs/first-flash-write.md). Neither the tool nor
the app's update is reachable through MCP.

```
cargo run -p logica-fnirsi-dla --example dla_boot -- describe
cargo run -p logica-fnirsi-dla --example dla_boot -- check code 0x1000 0x100     # or: check fpga 0 0x1000
cargo run -p logica-fnirsi-dla --example dla_boot -- verify application.bin      # reads only
cargo run -p logica-fnirsi-dla --example dla_boot -- commit application.bin --write
cargo run -p logica-fnirsi-dla --example dla_boot -- install application.bin --write
cargo run -p logica-fnirsi-dla --example dla_boot -- fpga fpga.bin application.bin --write
cargo run -p logica-fnirsi-dla --example dla_boot -- stay --write                # or: leave, restart
cargo run -p logica-fnirsi-dla --example dla_boot -- enter --write               # a running analyser into the bootloader
cargo run -p logica-fnirsi-dla --example dla_boot -- replace bootloader.bin --write
cargo run -p logica-fnirsi-dla --example dla_boot -- trial-sector --write        # one sector at the end of U38
cargo run -p logica-fnirsi-dla --example dla_boot -- rewrite-u38 FNIRSI.bin --write
cargo run -p logica-fnirsi-dla --example dla_boot -- hang --write                # a bench build of our firmware
```

- It goes on only if the device is our bootloader: byte 9 of the `0x81` reply is 2 and `0xC0`
  answers protocol version 1. FNIRSI's application and other bootloaders answer `0x81` too and
  are refused before any erase, program, check or commit is sent.
- Without `--write` it only reads (`describe`, `check`, `verify` and the comparison that every
  other subcommand starts with), says what it would do, and changes nothing. With `--write` it
  says what it is about to do and does it. Every subcommand that changes something needs
  `--write`.
- `trial-sector` is the first write of U38 to try: it erases the 4 KiB at `0xfff000`, programs a
  test pattern, compares and erases again. It refuses when that sector is not erased or the flash
  does not answer.
- `rewrite-u38` takes FNIRSI's firmware file and writes all of its FPGA image over the same one in
  U38, then commits the application as FNIRSI's (writing that too if the flash holds another). It
  refuses when U38 holds another image, unless a write of it stopped, and takes no `--kind ours`.
- `hang` tells a running firmware of ours that was built with `--features bench-hang` to hang, to
  try the watchdog. It is the one subcommand besides `enter` that talks to the application, and it
  writes no flash.
- Images are plain binaries; the application is linked at `0x1000`. An image is filled with
  `0xFF` up to a multiple of 4 bytes, and the record holds that length.
- `install` erases each sector when it is reached, programs 256-byte pages, asks for the CRC-32
  of the whole range and compares it with its own, and commits only if they agree. `fpga` takes
  "FPGA image whole" out of the record in force, writes and checks U38, and commits the
  application with the flag; it needs the application file that is installed, for the record's
  length and CRC-32. The app's update writes both images in the same order, the FPGA image first
  and one commit at the end ([DESIGN.md](DESIGN.md#an-update-as-the-host-does-it)).
- `--kind vendor` (default) or `--kind ours` sets the record's kind, and the watchdog flag follows
  it: never for FNIRSI's application, for ours only with `--watchdog`, because that path has not
  run on a device. `install` and `commit` keep "FPGA image whole" as the record in force has it
  (with no record, "whole" is assumed). They warn when no record vouches for it, because an update
  that stopped then may have left U38 half written.
- A reply that does not come is reported after a timeout (2 s; 3 s for an erase; 5 s and more for
  a check or commit, by length). The timeouts for a check of the code flash and of U38 are
  guesses with a margin; nobody has measured them.

The tests (`cargo test -p logica-fnirsi-dla --lib`) run this logic against `Commands::handle` on
the simulated flashes: an install with its padding, sector-by-sector erase order, refusals, a
reply that never comes, a device that is not ours, a read-back that differs (no commit is sent),
the update of both images stopped at every step (the power cut in each erase and program, each
command refused, each reply lost) and run again, boot selection and restart. What they cannot
show is how the real chip and WinUSB behave.

## What is not verified

- **It ran on one device only**, a DLA-32 Plus ([On a device](#on-a-device)). There it
  enumerates, reads and writes the code flash, reads U38, starts FNIRSI's application and has
  replaced itself. With 0.1.1 it has written a whole image into U38, and the watchdog has brought
  a hung firmware back into it. Updates whose host died in the middle were finished by a second
  try. An update or a replacement with the power cut has not run on a device.
- **U38 is driven blind.** The pins, the SPI0 registers and the poll limits are the open
  project's; the bootloader does not read the part's ID, so a different or absent part shows
  only as a failed read-back.
- **A power cut while the bootloader replaces itself can leave the analyser without a
  bootloader of ours.** From the erase until the first page is programmed, sector 0 has no
  whole bootloader. Whether the chip's factory bootloader then starts by itself is not
  measured; SW4 brings it up in any case ([On a device](#on-a-device)), with the case open. The tests show only that the first page is written last.
- **The Microsoft OS 2.0 descriptors do not give WinUSB on a computer that has WCH's driver.**
  Windows fetched them (2026-12-09), but the IDs are still `1a86:5537` and WCH's `CH375` driver
  matches the hardware ID, which outranks a compatible ID. The driver had to be replaced with
  WinUSB by hand; after that our USB library opened the device without a device interface GUID.
- How long the check at start takes on the chip.
- The start-up code assumes that the chip needs nothing before the jump at address 0 and that
  interrupts are off or harmless until the application sets them up.
- A full-speed host is not handled: the descriptors are those of a high-speed device.

Installing a bootloader erases FNIRSI's, which cannot be backed up with the case closed
([bootloader-research.md](../bootloader-research.md#tested-on-hardware-2026-12-09)). Logica does
not install it and does not offer to (ADR 0016); what it does is update an analyser that already
waits in it.

`replace` is the host side of `0xC5`: it refuses a file without our mark or with a configuration
word other than "not set" (that could change the chip's memory split or boot pin), programs the
new bootloader into the sector at `0x63000`, reads it back, sends `0xC5` and reads the
bootloader back in place. The chip's configuration and the application are not touched, unlike
an installation through the factory bootloader. It ran on the DLA-32 Plus on 2026-12-09, from
the app's firmware update, which uses the same code.

## On a device

One file for the DLA-16 Plus and the DLA-32 Plus. So far it has been installed on a DLA-32 Plus.

On 2026-12-09 the maintainer installed the 4,044-byte image (CRC-32 `ea431f43`) on a DLA-32 Plus
with WCHISPStudio through the chip's factory bootloader (button SW4; at first with the tool's default memory
allocation and configuration pin, which was a mistake, see below). What was seen since, all with commands that only read:

- It enumerates at high speed as `1a86:5537` and answers `0x81` and `0xC0`: our bootloader,
  protocol version 1, waiting because no application has been committed.
- `0xC3` over the first 4,044 bytes of the code flash gives `ea431f43`: the image is what was
  built.
- **The factory download erased far more than the first 4 KiB.** From `0x1000` to `0xFFFF` every
  word reads `0xF7F9BF11` (the chip's configuration word), so FNIRSI's application is gone. The
  settings block (`0x66000`) and the factory block (`0x6F000`) still hold data.
- `0xC3` over U38 gives the CRC-32 of the 32-channel FPGA image of FNIRSI's firmware 1.1: the
  FPGA image survived, and the bootloader's way of reading U38 works.

The same day FNIRSI's firmware 1.1 was installed through it with the app's firmware update
(ADR 0016): erase, program, check and commit of the application, and its start. The FPGA image
was left as it was. The analyser answers as a DLA-32 Plus with firmware 1.1 again.

**The chip's configuration matters, and WCHISPStudio writes it with the image.** Two of its
defaults are wrong for this board:

- **Memory allocation must be "RAMX 64KB + ROM 64KB".** With the default "RAMX 96KB + ROM 32KB"
  our bootloader ran, and started FNIRSI's application, but the application never appeared on
  USB. FNIRSI's application ends at about 53 KB, above the 32 KB that then run fast. Installing
  the bootloader again with 64/64 and repeating the update made it work.
- **The download pin must be "Download Cfg Pin PA13".** With "PA5" the factory bootloader is
  entered at every power-on, with nothing bridged, and the analyser takes about 10 s longer to
  start (the factory bootloader leaves after 10 s without a request): something on the board
  holds PA5 low at power-on. With PA13 the factory bootloader is no longer entered when the
  analyser is plugged in, and **SW4 brings it up**: the maintainer tried it and confirmed it
  (reported 2026-12-10). So on this board SW4 is the PA13 download pin, not PA5, and the way
  back through the factory bootloader stays open with this setting.

**The bootloader replaced itself over USB**, also on 2026-12-09 and from the app: the running
analyser was sent into the bootloader (`0x89 01`, `0x90`), the image with the fixed serial number
"1337" (4,072 bytes, CRC-32 `709548a2`) was written to the spare sector, checked, and put in
place with `0xC5`; then FNIRSI's firmware was started again. The chip's configuration and the
application were not touched. After that, FNIRSI's firmware was also installed once more from
the app, starting from the running analyser.

On 2026-12-24 `dla_boot describe` read the factory word at `0x6F018` for the first time,
`00 fa 00 00` (model byte `0xFA`, DLA-32 Plus), `check code 0 4072` gave `0x709548a2`, and
application firmware 0.1.0 was installed with `install` and `verify`
([what ran](../application/README.md#installed-on-2026-12-24-what-ran)). `rewrite-u38` without
`--write`, with FNIRSI's 1.1 file, reported that the file differs from U38: the 757,828 bytes read
as all ones, as a sleeping flash does after a load over USB, so the content of U38 was not
confirmed. U38 was not written. On 2026-12-26, with the flash woken by our firmware on its way into
the bootloader, the same command reported that the image matches U38 (CRC-32 `0x628c4e07`).

On the same day `trial-sector --write` was refused by 0.1.0 and changed nothing, for the reason in the
[changelog](CHANGELOG.md). The maintainer then replaced the bootloader with 0.1.1 over USB
(`dla_boot replace`); it reads back right, starts the application and is entered again. With it
`trial-sector --write` went through: the sector at `0xfff000` was written, read back right and
erased, and the FPGA image kept its CRC-32.

Then `rewrite-u38 --write` wrote FNIRSI's 1.1 image over itself: all 186 sectors in 18 s, read back
right, and FNIRSI's firmware started and captured. Last the watchdog: a bench build of our firmware
(52,864 bytes, CRC-32 `0xc85faba4`), installed with `--watchdog`, answered for 65 s, was made to
hang, and the bootloader answered at the second look, within 2 s, waiting because "the application
ran and then the watchdog reset the chip". `restart` started the firmware again from there.

Updates that stop, on the same day: the program that wrote was killed at the first sector of U38,
about halfway, near its end, and in the middle of the application, and the chip was then restarted by
command. Each time the bootloader waited and said why ("the record says the FPGA image is not whole",
or "the flash does not hold the application that was committed"), and the same update run again went
through. Then both images were changed from ours to FNIRSI's and back, with right captures after each.

Not run on a device yet: an update or a replacement with the power cut.
