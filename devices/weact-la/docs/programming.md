# Running firmware of our own

What is known about putting a program of our own on the WeAct Studio Logic Analyzer V2: where it
goes, how it gets there, what can go wrong, how to come back, and whether it is worth it. The idea
is #331; the driver for the maker's firmware is #324.

**Research only (2026-12-25).** Nothing was written to a device, and nothing was sent to one. Every
fact says how sure it is: **documented** (a source, in brackets, listed at the end), **observed**
(seen on a device), **inferred** (a conclusion, with its reason) or **unknown**.

## In short

- **It is possible.** The maker keeps a third of the flash, 304 KB, for a program of the owner's
  and publishes the way to load it.
- **The first write is a small risk, not none.** The third slot is far from the maker's bootloader,
  and that bootloader is entered with the button before any application runs. What is not known is
  how much its erase command erases.
- **A damaged bootloader has no published way back.** The maker does not publish its image. It takes
  a debug probe and an image from somewhere.
- **The hard part is sampling.** The only part of the chip known to take 16 inputs at these rates is
  one that WCH does not document; it offers a binary library instead. USB 3, which was the hard
  part on the DLA's CH569, is documented here and has a driver in Rust.
- **Recommendation:** finish the driver first. Then the cheap steps up to a counting stream over
  USB 3, and stop there until the sampling question has an answer.

## 1. Memory and applications

| Address | Size | What | How sure |
|---|---|---|---|
| `0x08000000` | 24 KB | the maker's bootloader ("IAP") | documented [W1] |
| `0x08006000` | 304 KB | slot 0, the logic analyser | documented [W1] |
| `0x08052000` | 304 KB | slot 1, USB-serial and CMSIS-DAP | documented [W1] |
| `0x0809E000` | 304 KB | **slot 2, the owner's own** | documented [W1] |
| `0x080EA000` | 24 KB | settings, the chosen slot among them | documented [W1] |
| `0x1FFF0000` | 56 KB | WCH's own bootloader, in the chip | documented [C2] |
| `0x1FFFF800` | 256 B | the option bytes | documented [C2] |

The five parts of the main flash add up to its 960 KB. The flash is erased in sectors of 8 KB or
blocks of 64 KB [C2]. Every slot starts on a sector boundary, but **slot 2 does not start on a 64 KB
boundary**: the block that holds its start also holds the end of slot 1. So a tool that erases by
blocks would damage slot 1 (inferred from the addresses).

**Choosing an application** (documented [W1]):

- Holding the button for 2 s in a running application moves on to the next slot. For slot 2 this
  works only if the program there does it itself (inferred: nothing else runs then).
- Holding the button **while powering on** stays in the bootloader. Each press then moves one slot
  on; 3 s of quiet start it. Without a press it waits as `1a86:fe17` for a file.
- Writing a slot makes it the one that starts.

**What a program in slot 2 must look like:**

- The upgrade tool takes a plain `.bin` with a start address, or a `.hex`, and pads it to 8 KB. Its
  description names no header, checksum or signature; it compares what it wrote byte by byte
  [W3]. That none is needed is therefore inferred. The bootloader refuses an "empty slot" [W3]; how
  it decides that is unknown, probably from the erased value of the first bytes.
- The bootloader jumps to the slot's start, presumably on the V3F core with the program's first
  instruction at `0x0809E000` (inferred: the chip starts only the V3F, and the V5F waits until the
  V3F wakes it at an address it gives [R3] [R4]).
- So a program is linked for that address, brings its own interrupt vector table and sets it up
  itself, and holds the code of both cores if it uses both.
- In which state the bootloader leaves clocks, interrupts, watchdog and USB is **unknown**. A
  program should set up everything it needs.

**The maker's template.** `Slot2_Example/` in the maker's repository holds a MounRiver project and
WCH's startup code and peripheral library (seen from the file names). The repository has **no
licence**, so we may not use its code, and it was not opened. Its built image is published as
`SLOT2_CH32H417_Example_APP.bin` [W2]. The two descriptions disagree about it: one says that it is a
USB serial port that prints board information [W2], the other that it does not show up on USB [W3].

## 2. Ways to load a program

| | The maker's bootloader | WCH's bootloader in the chip | Debug port |
|---|---|---|---|
| Way in | button at power-on, or command `0xae` to the running analyser | a USB or serial condition at power-on | a WCH-LinkE probe |
| Connection | the USB-C socket, HID `1a86:fe17` | PA11 and PA12 (USB), or two serial pins | PB8 and PB9, or one wire |
| Opening the case | no | yes, if the pins can be reached at all | perhaps not, see below |
| Tool on macOS | the maker's U3LogicAnalyzer | `wchisp`, whose README does not name this chip | `wlink`, whose README does |
| Can it touch the other slots? | any slot, one at a time | yes, everything | yes, everything |
| Can it touch the maker's bootloader? | "can only be replaced over SWD" | yes | yes |
| Can it erase everything or lock the chip? | not that is documented | yes | yes |

### The maker's bootloader

This is the way for everything below. The README of the upgrade tool documents the protocol [W3]:

| Code | Command | Data |
|---|---|---|
| `80` | write | length (at most 62), data; an empty packet ends the data |
| `81` | erase | start address, 4 bytes, little-endian |
| `82` | compare | length (at most 56), address, data |
| `83` | finish | none; starts the application, usually without an answer |
| `85` | restart | none; starts the chosen slot |
| `86` | choose a slot | the slot's number |

The answer is two bytes, `00` and an error code. **Not said:** how much an erase erases, how a
write finds its address, and whether the bootloader refuses addresses outside the slots. We do not
write a tool of our own until that is known. The tool's source is GPL-3.0 and closed to us.

The maker's upgrade tool is built for Windows only. On macOS the maker's analyser program writes
firmware too (**Help**, **FW Update**, with a choice of image and slot) [W1] [W2]. Only the
maintainer runs a vendor program.

### WCH's bootloader in the chip

- USB uses PA11 and PA12, **not** the pins of the USB-C socket. At power-on it wants PA12 high and
  PA11 low. Serial uses PB6 and PB7 on the QFN128 package and PA9 and PA10 on the QFN88 [C4].
- **The QFN68 package has no such bootloader** [C4]. Which package the board has is unknown; one
  look at the chip tells it (`CH32H417MEU6` is the QFN88, `WEU6` the QFN68).
- An empty chip goes there by itself. Two option bits switch it off; the factory leaves it on [C4].
- Whether the board brings those pins out is unknown. They are not on the 20-pin header [W1].

### The debug port

- One wire by default, or two (PB8 clock, PB9 data) [C1]. It is on after a reset until a program
  switches it off [C1].
- **PB8 and PB9 are also the USB 2.0 data lines** [C1]. If the board wires them to the USB-C socket,
  as USB 2.0 needs, a probe could reach the chip through a USB-C breakout without opening the case.
  That is inferred, and it shares the wires with a running USB 2.0 connection. Test pads are
  unknown.
- The probe is a **WCH-LinkE**. `wlink` (MIT or Apache-2.0, with a macOS build) lists the CH32H417
  as tested [R1]. Whether its write command erases more than it writes is unknown for this chip.
- WCH's programs have an "Erase All" option; with it the maker's bootloader is gone [C4].

## 3. The way back

| What is damaged | What still works | The way back |
|---|---|---|
| The program in slot 2 | the bootloader, slots 0 and 1 | hold the button at power-on, press until slot 0 is chosen |
| Slot 0 or 1 | the bootloader | the same way in, then write the maker's file for that slot |
| The settings | the bootloader, most likely (inferred) | unknown what it does without them |
| The maker's bootloader | nothing by USB-C | a probe, and an image of it, which is **not published** |
| Read protection set, then removed | nothing | removing it erases the whole main flash [C2], the bootloader with it |

- **Files:** the maker publishes images for all three slots, and older ones [W2]. It publishes none
  of the bootloader.
- The maker calls the button at power-on "the only recovery path" [W1]. It depends on the
  bootloader being whole, and on nothing in slot 2.
- **Read protection.** While it is on, the flash cannot be read from outside, and the first 8 KB
  cannot be written [C2]. Whether the maker switched it on is unknown. If so, the bootloader cannot
  be saved first, and a probe can only replace everything.
- **What could really lock us out:** a program of ours that writes the flash or the option bytes. It
  could erase the bootloader, protect sectors or switch off WCH's bootloader. Nothing in the chip
  stops it. Even then a probe can erase and rewrite the chip (inferred: the manual names no
  permanent lock), but the maker's bootloader would be lost.

**Before a first write to slot 2:**

1. The way into the bootloader and back to slot 0 was tried once with the button alone. By the
   maker's description that writes only the chosen slot into the settings.
2. The maker's image for slot 0 is at hand.
3. The program contains **no code that writes the flash or the option bytes**. A check of the
   finished image looks for the flash controller's address and its unlock keys.
4. The program is linked for `0x0809E000`, is smaller than 304 KB, and drives none of D0 to D15.
5. Nothing is connected to the terminals.
6. The maintainer said yes to this one write.

## 4. The chip for our purpose

| | CH32H417 | How sure |
|---|---|---|
| Cores | QingKe V5F at up to 400 MHz, V3F at up to 160 MHz, both with single-precision floating point | documented [C1] |
| Bus | up to 160 MHz | documented [C1] |
| RAM | 896 KB: 512 KB shared, 128 KB for code and 256 KB for data close to the V5F | documented [C1] |
| DMA | two controllers with 8 channels each; they may reach the V5F's memories if allowed | documented [C2] |
| Flash | about as fast as a 25 MHz clock, so fast code runs from RAM | documented [C2] |
| USB 3 | 5 Gbit/s; WCH measured 447 MB/s to the computer | documented [C5] |

**USB 3 is the easy part here.** The manual describes the controller register by register in a
chapter of its own. The names and bits of its link registers are those of the CH569, for which WCH
documents nothing ([usb3-research.md](../../../firmware/usb3-research.md)). `ch32-hal` has a
SuperSpeed device driver for it (MIT or Apache-2.0) [R2]. What we learned about link training on the
DLA should help, and the CH32H417's manual may answer open questions there.

### Sampling 16 inputs

| Way | Rate | Documented? |
|---|---|---|
| UHSIF, a parallel interface | 32 bits at up to 125 MHz, 500 MB/s | **no** |
| DVP, the camera interface | 8, 10 or 12 bits at up to 150 MHz | yes [C2] |
| A timer and DMA, or a loop on the V5F | a few MS/s (a guess, to be measured) | yes [C2] |

The maker's firmware uses **UHSIF**: the maker's protocol description names it, and D0 to D15 are its
lines 16 to 31 in order [C2], which are its data bits 0 to 15 by default [C3]. It is the only way
seen to 16 channels at the board's rates. But:

- The reference manual gives it ten lines and points to a library [C2]. WCH's UHSIF manual describes
  that library's functions, not the registers [C3]. The library, `libUHSIF.a`, exists only as a
  binary, in a repository without a licence. `ch32-data`, which describes the chip's registers for
  Rust, has no UHSIF either [R5].
- All WCH documents say 125 MHz at most. The maker's firmware offers 200 MS/s, so either it runs the
  part beyond its limit or it uses it in a way WCH does not describe. Both are guesses.
- UHSIF is made for a partner that says when data is valid. How the maker makes it sample steadily
  without one is unknown.

**DVP is a documented way to eight channels.** D9 to D12 can be its lines 0 to 3 and D2 to D5 its
lines 4 to 7 [C1]: a whole 8-bit camera port. It takes its clock and two sync signals from pins that
are not on the header [C1] [W1]. Whether the chip can drive that clock itself, or whether it would
take a wire on the board, is unknown.

The slow way is documented completely, but has to read four ports for one sample, because the 16
channels lie on ports A, C, D and F.

### What is left for the processor

Rough numbers, calculated and not measured. They assume the sample stream goes from UHSIF into the
shared RAM and from there to USB without the processor touching it, as the maker's 16 KB blocks
suggest.

| | At 16 channels and 200 MS/s (400 MB/s) |
|---|---|
| Blocks of 16 KB | 24,400 a second, one every 41 us |
| V5F cycles for each block | 16,400 |
| V5F cycles for each sample | 2 |

- **A header with a block number: yes.** It costs perhaps a few hundred cycles a block, and 16 bytes
  in 16 KB are 0.1 % of the link. It would end the worst weakness of the maker's stream, in which a
  lost stretch cannot be seen.
- **A checksum of the data: no** at the top rate. That is one cycle a byte, and the bus runs at less
  than half the core's clock. USB protects the data on the wire already.
- **Run-length packing: only at low rates.** Two cycles a sample are not enough at 200 MS/s. At
  20 MS/s and below (20 cycles) it looks possible, and there the link has no need of it. It would
  save memory on the computer, not make captures faster.
- **A trigger: probably, on an edge,** if the chip's edge interrupt notes the block and the processor
  then searches only that block. Pins of the same number on different ports share one interrupt line
  [C2], so D3 and D13, D4 and D14, and D5 and D15 cannot be watched at the same time. A pattern
  over several channels at 200 MS/s: no.
- **The buffer** could grow from 256 KB to perhaps 400 KB, from 0.66 to 1 ms. That does not cure a
  computer that is too slow.

So firmware of our own would make lost data visible and could add a simple trigger. It would not
make the analyser faster.

### Rust

- Target: `riscv32imafc-unknown-none-elf`, or `riscv32imac-unknown-none-elf`, which our DLA firmware
  uses.
- `ch32-metapac` 0.3.0 (registers), `qingke` and `qingke-rt` 0.8.4 (start and interrupts), all MIT or
  Apache-2.0, so they fit Apache-2.0. Support for both cores came in 2026.
- `ch32-hal` (MIT or Apache-2.0) covers most of the chip, USB 3 and the kind of light this board has
  among it. It is not released in a current version, asks for a recent nightly compiler [R2], and our
  toolchain is pinned to a stable one. The register crate alone avoids that.
- Code we may **not** use: WCH's SDK and libraries (no licence in the repository) and the maker's
  example. They were not opened.

## 5. Recommendation

**Worth doing as a side project, not as the way to a better analyser.** The maker's firmware already
reaches the chip's limits; what ours would add is a stream that can be checked. The way to it leads
through a part of the chip nobody documents. The driver (#324) comes first, and the DLA stays the
device where our own firmware and gateware pay off.

| Step | What it shows | Needs from the maintainer | Risk |
|---|---|---|---|
| 0 | The bootloader and all slots can be reached with the button | does it by hand with nothing connected (slot 1 drives terminals); reads the chip's marking | next to none: only the chosen slot is written |
| 1 | The maker's example image goes into slot 2 with the maker's program, and slot 0 still captures afterwards | a yes, and runs the vendor program | small: the maker's own way |
| 2 | **Our light in slot 2:** the V3F only, the light in a colour no other application uses. The way back is the button at power-on | a yes for this write | small, see the list above |
| 3 | Both cores run, the V5F at 400 MHz | a yes for each write | as step 2 |
| 4 | A counter pattern over USB 3, checked by a program on the computer, under USB names and IDs of our own | a yes for each write | as step 2 |
| 5 | 16 inputs at a few MS/s by the documented way, in blocks with a number, read by Logica | a yes for each write; a signal of at most 3.3 V | as step 2 |
| 6 | **Decision: UHSIF** | see below | |
| 7 | Sampling at the full rates | depends on 6 | |

Step 1 comes before any code of ours because it tries the way in and the way back with files that
are known to work. A **WCH-LinkE is not needed for steps 0 to 5**, but it is the only way back from a
damaged bootloader and shows why a program does not start. It should be there before step 2.

**Open for the maintainer:**

1. Is this wanted at all, and after what?
2. **UHSIF.** Ask WCH for its registers and for a licence for the library (recommended, and it costs
   an e-mail). Or find the registers out by measuring on our own device, or settle for eight channels
   through DVP if its clock can be had. Linking WCH's binary is out: everything in `firmware/` is our
   own code.
3. A decision record is needed before step 5. ADR 0016 lets the app write firmware only to a device
   in **our own** bootloader, and this device has the maker's. Until then every write is a step at
   the bench with the maker's program.
4. May we ask the maker whether the example may be used, and for an image of the bootloader? A saved
   bootloader makes everything here much safer.

## What is unknown

- How much the bootloader's erase command erases, and whether it refuses its own addresses.
- What the bootloader checks before it starts a slot, and in which state it leaves the chip.
- The chip's package, and so whether WCH's bootloader exists on it.
- Whether read protection is on.
- Whether the debug port can be reached through the USB-C socket.
- The registers of UHSIF, and how it samples at 200 MS/s.
- Where DVP could get its clock from.

## Sources

All looked at on 2026-12-25. In the maker's and WCH's repositories only the files named here were
opened, together with the lists of file names.

| | Source | Licence |
|---|---|---|
| W1 | README of [WeActStudio.LogicAnalyzerV2](https://github.com/WeActStudio/WeActStudio.LogicAnalyzerV2) at `36a5053`, and its user guide | none stated |
| W2 | `Firmware/README.md` of the same repository | none stated |
| W3 | README of [CH32H417_LogicAnalyzer_Upgrade](https://github.com/WeActStudio/CH32H417_LogicAnalyzer_Upgrade) | GPL-3.0 or later; README only |
| C1 | WCH, CH32H417 datasheet V1.9 | WCH's document |
| C2 | WCH, CH32H417 reference manual V1.8: chapters 1, 4, 10, 27, 29, 46 and 47 | WCH's document |
| C3 | WCH, UHSIF development manual V1.0. It shows a few calls of the library as examples | WCH's document |
| C4 | WCH, CH32H417 evaluation board reference V1.5 | WCH's document |
| C5 | WCH, USB 3.0 speed test of the CH32H417 V2.1 | WCH's document |
| R1 | README of [wlink](https://github.com/ch32-rs/wlink) | MIT or Apache-2.0 |
| R2 | README of [ch32-hal](https://github.com/ch32-rs/ch32-hal), its pull request 255 | MIT or Apache-2.0 |
| R3 | README of `examples/ch32h417` in ch32-hal | MIT or Apache-2.0 |
| R4 | [ch32h417-bare-metal-guide](https://github.com/no010/ch32h417-bare-metal-guide) at `29f2aa9`, chapters 1 and 2, text without the code blocks | MIT |
| R5 | File names of [ch32-data](https://github.com/ch32-rs/ch32-data) | MIT or Apache-2.0 |

C3 to C5 are PDF files in WCH's repository [openwch/ch32h417](https://github.com/openwch/ch32h417),
which states no licence. `wchisp` is GPL-2.0; only its README was read.
