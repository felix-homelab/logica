# The first write of the FPGA's flash, step by step

This page is the order in which to try writing U38, the flash with the FPGA image, and the watchdog
on a DLA-32 Plus, smallest first (#240). **Steps 1, 3, 5 and 6 are done** (2026-12-26), 3 and 6
without the unplugging they ask for: the analyser was restarted by command. Step 7 ran once. Parts
of steps 2 and 4 ran, as each says; they have to be run again with the images meant. Every step is
the maintainer's alone, or an assistant's after a yes to that one step.

**Stop at the first result that is not the one written here**, and note what was printed.
Nothing below ever writes the bootloader's own part of the flash (`replace` does, and is no
step of this list).

At hand before the first step: FNIRSI's firmware file for this model (called `FNIRSI.bin`
here; never committed), WCHISPStudio, and access to the button SW4.

`dla_boot` below stands for `cargo run -p logica-fnirsi-dla --example dla_boot --`, and
`dla_fw` for `cargo run --release -p logica-fnirsi-dla --example dla_fw --`. Without `--write`,
no `dla_boot` command writes anything; with it, it first says what it will write and where.

Two things recur:

- **Into the bootloader and back.** `dla_boot enter --write` sends a running analyser into the
  bootloader, and `dla_boot leave --write` followed by `dla_boot restart --write` starts the
  application again. `enter` and `leave` each store one byte in the settings block of the MCU's
  flash, which is a write, though one that has run many times.
- **The two images of the MCU firmware**, both built from the same source:

  ```
  cargo build -p logica-dla-firmware --profile firmware --target riscv32imac-unknown-none-elf
  node scripts/firmware-image.mjs target/riscv32imac-unknown-none-elf/firmware/logica-dla-firmware --limit 61440 --bin application.bin
  cargo build -p logica-dla-firmware --profile firmware --target riscv32imac-unknown-none-elf --features bench-hang
  node scripts/firmware-image.mjs target/riscv32imac-unknown-none-elf/firmware/logica-dla-firmware --limit 61440 --bin bench.bin
  ```

  `bench.bin` has one command more, with which it hangs. It is for step 3 only, and never for a
  release.

## 1. Look (writes nothing)

In the bootloader (`enter --write` first, if it runs an application):

```
dla_boot describe
dla_boot check code 0 4072
dla_boot rewrite-u38 FNIRSI.bin
```

To be seen:

- `describe`: our bootloader, protocol version 1; a line with the four bytes of the factory word
  at `0x6f018` and "FNIRSI DLA-32 Plus". On the maintainer's analyser they are `00 fa 00 00`
  (2026-12-24).
- `check`: `0x709548a2`, the released bootloader 0.1.0.
- `rewrite-u38` without `--write`: "The FPGA image of the file matches U38", and a dry run.

Stop if the model is not the DLA-32 Plus (see [below](#if-the-model-is-not-known)), if the sum of
the bootloader differs, or if U38 does not hold the file's image.

Run on 2026-12-24: `describe` and `check` gave what is written here. `rewrite-u38` with FNIRSI's
1.1 file said that it differs from U38, because the 757,828 bytes read as all ones. That is what a
flash left asleep by a load over USB gives, so the content of U38 was not confirmed either way:
unplug and plug in, and run the step again, before going on.

**Done on 2026-12-26**, with our firmware `ec9a748`, after a night of designs loaded over USB and
without unplugging: `dla_fw bootloader` wakes the flash before it restarts the chip, and writes
nothing. `describe` and `check` gave what is written here, and `rewrite-u38` with FNIRSI's 1.1 file
said that its FPGA image **matches U38**: 757,828 bytes, CRC-32 `0x628c4e07`, the same in five more
reads. So that file is the backup of what U38 holds; the bootloader reads nothing out. By their
checksums, all bytes from the image's end at `0xb9044` to the end of the 16 MiB are erased, so our
image of 763,724 bytes, one sector longer, covers nothing else. `dla_boot restart --write` alone
brought our firmware back in about a second, also without a write.

## 2. The new firmware, without the watchdog (writes the MCU's flash only)

```
dla_boot enter --write
dla_boot install application.bin --write --kind ours
dla_boot leave --write
dla_boot restart --write
```

To be seen: "Installed and committed", then the analyser comes up with our firmware on USB 3 by
itself. Try: 50 replugs, a USB 2 port, a hub, the computer asleep and awake, `dla_fw usb3 leave`
and `dla_fw load <design>`. U38 is not touched.

Stop if it does not come up every time. The way back is `dla_boot enter --write` and
`dla_boot install FNIRSI.bin --write`.

Run on 2026-12-24 in part, with an image older than `main`'s (that of `6d1c96e`, which starts on
USB 2): the four commands and `dla_boot verify` went through, and `dla_fw load` of a design and
`usb3 stay` worked. The first start took 15 to 20 s to answer, cause open
([what ran](../../../firmware/application/README.md#installed-on-2026-12-24-what-ran)). The replugs,
the USB 2 port, the hub and the sleep were not tried, so the step has to be run with `main`'s image.

## 3. The watchdog (writes the MCU's flash only)

```
dla_boot enter --write
dla_boot install bench.bin --write --kind ours --watchdog
dla_boot leave --write
dla_boot restart --write
```

Wait a minute and see that it still runs (`dla_fw describe`). Then:

```
dla_boot hang --write
dla_boot describe
```

To be seen: "The firmware answers no more", and after a moment `describe` finds the bootloader,
waiting because "the application ran and then the watchdog reset the chip". Unplug and plug in:
the firmware starts again.

`hang` writes nothing. Stop if the firmware still answers (it is not the bench build), or if no
bootloader appears: then the watchdog does not work, and unplugging starts the firmware again.

Afterwards put the normal image back: the four commands of step 2.

**Done on 2026-12-26** with bootloader 0.1.1 and a bench build of 52,864 bytes (CRC-32 `0xc85faba4`):
it answered 32 times of 32 in 65 s, hung when told to, and the bootloader answered within 2 s with
that reason. `restart` started the firmware again. Not unplugged.

## 4. The release candidate's own design, over USB (writes nothing)

```
dla_fw load <the design from the draft release>
dla_fw design
```

To be seen: the design reports itself, every mode captures, the outputs are off at the start,
and a long run passes. The design is in the FPGA's memory only; U38 is untouched.

Stop at any mode that does not work: there is no reason to write an image that fails here.

Run on 2026-12-24 in part, with builds 246 and 245 (not those of a draft release): both reported
themselves and captured, with nothing wired. No long run, no output, and no real signal.

## 5. One sector at the far end of U38 (the first write of U38)

**Unplug the analyser and plug it in first.** That wakes the flash: one that a load over USB
left asleep ignores every write.

```
dla_boot enter --write
dla_boot trial-sector
dla_boot trial-sector --write
```

It writes the 4 KiB at `0xfff000` and nothing else: erase, program a test pattern, compare,
erase again. FNIRSI's image ends far below. It refuses when the sector does not read as erased,
and when the start of U38 reads as all ones or all zeros, as a sleeping flash does.

To be seen: "The sector at 0xfff000 of U38 is erased", then "The trial sector was written, read
back right, erased again and reads as erased". Then `dla_boot leave --write` and
`dla_boot restart --write`.

Stop at anything else. The sector is left as it is; nothing lives there.

**Run on 2026-12-26 with bootloader 0.1.0, and stopped:** the dry run went through, the write ended
with "The bootloader refused program (0xC2)". Nothing was changed: the FPGA image kept its CRC-32 and
the last 64 KiB still read as erased. The cause, measured with a bench image of the firmware: 0.1.0
raises the flash's select line too briefly between two commands. The flash is not write protected
(status registers all zero) and took a command after a write enable 24 times of 24 with a long gap,
0 times of 24 with that of 0.1.0. **This step and all after it need bootloader 0.1.1.**

**Done on 2026-12-26 with bootloader 0.1.1**, put in place with `dla_boot replace` just before: the
sector was written, read back right, erased again and reads as erased. The FPGA image kept its
CRC-32, everything behind it still reads as erased, and the firmware started again.

## 6. FNIRSI's image over itself (writes U38, and the MCU's flash)

The first full write uses the image that is known to work, and shows the way back before it is
needed.

```
dla_boot enter --write
dla_boot rewrite-u38 FNIRSI.bin
dla_boot rewrite-u38 FNIRSI.bin --write
dla_boot leave --write
dla_boot restart --write
```

It first takes "FPGA image whole" out of the record, then erases and programs every sector of
the image from address 0 (186 sectors for the image of firmware 1.1), compares the CRC-32,
writes FNIRSI's application if the flash holds another, and commits. It refuses an image that
U38 does not hold, unless a write of it stopped.

To be seen: "U38 is written and reads back right, and the record is committed". Then unplug,
plug in, and capture with Logica.

**Done on 2026-12-26** with bootloader 0.1.1: 186 sectors in 18 s, the CRC-32 of the image
(`0x628c4e07`) right and everything behind it still erased. After a restart, not an unplugging,
FNIRSI's firmware 1.1 captured 8 channels at 100 MS/s through Logica, with every edge of the test
board's signal within 20 ns of its place. Then our firmware was put back.

If it stops in the middle, the bootloader waits and starts nothing; run the same command again.
If it cannot be written at all, stop: the MCU and its bootloader are not affected, and a design
can still be loaded from the bench (`dla_fw load`, with our firmware installed).

## 7. Our package, from the app (writes U38 and the MCU's flash)

From the app of the same draft release (not built yet, #240 slice 10; so is step 8). Then 50 cold starts,
each with a capture.

**Run once on 2026-12-26**, with a package that is not of a draft release: version 0.1.0, firmware
`ec9a748` (52,720 bytes, CRC-32 `0x5ef420b6`, on the analyser already), design "fast release" of
build 254 (763,724 bytes, CRC-32 `0xe9619bc0`), bootloader 0.1.1. The maintainer installed it from
the app, unplugged the analyser and plugged it in. It came up on USB 3 with our design answering,
nothing loaded. Captures of the test board's signal were right on 2, 4, 8, 16 and 32 channels (1
GS/s to 50 MS/s), and three runs of 8 s at 500, 250 and 125 MS/s judged 154.8 million steps, none
wrong, nothing dropped. The record says "ours, FPGA image whole, watchdog on"; both images and the
bootloader have their CRC-32. That is one cold start, not 50.

## 8. Back to FNIRSI's from the app, and ours again (writes both)

Choose `FNIRSI.bin` in the app's firmware update, capture, and install ours again. The record
of FNIRSI's application has the watchdog off: check that with `dla_boot describe` in between.

**Done with the bench tool on 2026-12-26**, not from the app: `install` and `fpga` with FNIRSI's 1.1
file over our pair, a capture, then the same with ours. Both captured the test board's signal right,
and FNIRSI's record has the watchdog off.

## 9. Power cuts (writes both)

Cut the power four times: just after the update has taken "FPGA image whole" out of the record,
in the middle of U38, in the middle of the application, and just before the commit. Each time
the bootloader waits with the reason, and the update runs again to the end.

**Tried without cutting the power on 2026-12-26:** the writing program was killed at the first sector
of U38, about halfway, near its end and in the middle of the application, and the chip restarted by
command. Each time the bootloader waited with the reason and the update ran again to the end. Not
tried then: the power itself, which can also end a program or an erase halfway, and the moment before the
commit.

**With the power, on 2026-12-30:** the cable was pulled while Logica 0.4.0 wrote U38, at its start and at
about half. Both times the bootloader waited because the FPGA image was not whole, and the same update then
ran to the end. Not tried with the power: in the middle of the application, just before the commit, and
during a start.

## If the model is not known

The model byte is read from the factory word at `0x6F018` through the bootloader's CRC-32 of those
four bytes, which ran on the maintainer's DLA-32 Plus on 2026-12-24 (`00 fa 00 00`). If `describe`
says "no model Logica knows", the app writes no firmware file to this analyser, FNIRSI's included.
Report the four bytes.

A firmware can still be installed with `dla_boot`, which does not ask for the model:

```
dla_boot enter --write
dla_boot install FNIRSI.bin --write
dla_boot leave --write
dla_boot restart --write
```

`install` takes the MCU application out of the file (or takes a plain image, with `--kind ours`
for ours) and does not touch U38. That is enough while U38 holds the FPGA image that goes with
it; `dla_boot rewrite-u38 FNIRSI.bin` without `--write` says whether it does. If U38 holds
another, `dla_boot fpga FNIRSI.bin FNIRSI.bin --write` writes it afterwards. **Nothing checks
the model then:** with the other model's image the analyser cannot capture until the right file
is written, in the same way.
