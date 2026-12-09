# Bootloader skeleton (a size trial)

**Not a bootloader to install. It has never run on a device.** It was written on 2026-12-09 to
answer one question of [bootloader-research.md](../bootloader-research.md): does a bootloader
for the analyser's CH569, written in Rust, fit the 4 KiB the board's flash layout leaves for it?

What a real bootloader should look like is drafted in [DESIGN.md](DESIGN.md).

## The answer

**Yes, with room.** Built with the pinned toolchain (Rust 1.100.0) for
`riscv32imac-unknown-none-elf`, the image is **3,000 bytes of 4,096** (73 %), 1,096 bytes left.
Nothing was tuned for size beyond the build profile.

| Part | Bytes |
|---|---|
| Start decision, command loop and USB 2 device (one function after inlining) | 1,570 |
| Code flash: read, sector erase, page program, read-back | about 1,030 |
| `memset` and `memcmp` from the compiler's support library | 136 |
| Flash bounds check | 58 |
| Start-up code, identity words, configuration word | 54 |
| Descriptors and other constants, padding | about 150 |

For comparison, the open firmware project's bootloader for the same board (C, built locally from
its MIT source with xPack GCC 15.2.0 and its own flags) is 3,724 bytes. It does more: it also
writes the FPGA image into the SPI flash U38, answers a CRC-32 of it and starts a watchdog for
its own application.

What the 1,096 bytes still have to pay for before this is a bootloader, with no measurement yet:

- the FPGA image: the SPI flash U38 on PA12 to PA14, the first sector held back and written last;
- a commit record with a CRC-32 of the application, checked at every start;
- the improvements listed in the research note: a stay-in-bootloader mark in
  `R8_GLOB_RESET_KEEP`, a count of failed starts, a serial number from the chip's ID, Microsoft
  OS 2.0 descriptors, an update of the bootloader itself that survives a power cut.

How large these come out in Rust is not known, and the FPGA part is likely the largest. Whether
the whole bootloader fits is therefore **still open**; what the trial shows is that the base
(start-up, USB 2, code flash, the update commands with read-back) leaves a quarter of the space.
The two numbers above are not a like-for-like comparison of Rust and C, since the two programs
do different things. If it does not fit, the two-stage design of the research note is the way
out.

## What it does

- Starts at address 0 with a jump, places the configuration word `0xF7F9BF11` ("not set") at
  `0x14` on purpose and the mark `LGCA` at `0x04`, sets the stack and switches to 120 MHz.
- Starts the application at `0x1000` unless the last reset came from the watchdog, the boot
  selection byte (`0x66004`) is 1, or the first word of the application is erased.
- Otherwise enumerates as a USB 2 high-speed device, `1a86:5537`, one vendor interface, commands
  out on `0x02`, 64-byte replies in on `0x82`. Polled, no interrupts.
- Answers `0x81` (version; byte 9 is 2 for this bootloader), `0x82` and `0x83` (an application
  image, in pieces of up to 508 bytes), `0x89` (boot selection) and `0x90` (restart).
- Reads every piece back after writing it and writes the first word of the image last, so an
  image that stops half way is not started.
- Erases and writes only the application's range (`0x1000` to `0x65000`) and the settings
  sector, never its own sector or the factory block. The check is in one place.
- Has no path that panics. 4 KiB have no room for panic messages, so a panic left after
  optimisation fails the link instead of growing the image.

The commands and the layout are the ones the board's bootloaders already use, so that the
vendor's application would run unchanged. They are not a decision about our protocol.

## How it is built

```
src/lib.rs      the Hardware trait: flash read, erase, write, reset cause, reset
src/layout.rs   where things are in the code flash, and what may be written
src/loader.rs   the start decision and the commands
src/usb.rs      descriptors and the standard control requests
src/sim.rs      a flash on the computer, for the tests
src/main.rs     the image: start decision, command loop, panic handler   (chip only)
src/start.rs    the first bytes of the image and the code before main    (chip only)
src/ch569.rs    registers, clock, reset, code flash                      (chip only)
src/usb2.rs     the USB 2 device registers                               (chip only)
bootloader.ld   the linker script; one byte over 4,096 fails the build
```

Everything that decides something is in the library and does not touch a register; the tests
run it on the computer against a simulated flash (`cargo test -p logica-dla-bootloader`). The
program is built for the chip only and is empty on the computer, so `cargo build` and
`cargo test` of the workspace work as before.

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

- **Nothing ran on a device.** The register sequences for the clock, the reset, the code flash
  and the USB 2 device follow the sources in [PROVENANCE.md](PROVENANCE.md), but the Rust code
  is new, and whether it enumerates, reads and writes flash correctly on the chip is unknown.
- The start-up code assumes that the chip needs nothing before the jump at address 0 and that
  interrupts are off or harmless until the application sets them up.
- A full-speed host is not handled: the descriptors are those of a high-speed device.

Installing a bootloader erases FNIRSI's, which cannot be backed up with the case closed
([bootloader-research.md](../bootloader-research.md#tested-on-hardware-2026-12-09)), and
offering one needs a decision record first. Do not flash this.
