# Logica's own firmware for the DLA-16 Plus and DLA-32 Plus

For a person with a FNIRSI DLA-16 Plus or DLA-32 Plus who considers replacing FNIRSI's firmware.

## Where it stands (2027-01-01)

Both models are supported. Read the points below before you decide: they say what was tried on which.
The MCU firmware is one image for both; only the FPGA design differs, so there are two packages.
No release's own package has run on a DLA-16 Plus; a trial build from before the first release ran on
one, tested by its owner.

- **The newest release is DLA firmware 0.1.1** (2027-01-01); 0.1.0 of 2026-12-31 was the first. It
  changes the microcontroller's firmware: the PWM outputs can be changed while a capture runs (with
  Logica 0.5.0 or later), they go off 5 seconds after the computer falls silent also during a capture,
  and a block of samples damaged inside the analyser ends the capture with its reason
  ([all changes](../../firmware/application/CHANGELOG.md)). The FPGA design is built from the same
  sources as 0.1.0's. It was tried on one DLA-32 Plus as a trial build of the same code, not on a
  DLA-16 Plus.
- The firmware has releases of its
  own, apart from Logica's, in the [list of DLA firmware releases](https://github.com/felix-homelab/logica/releases?q=dla-firmware).
  How it compares with FNIRSI's is in
  [PERFORMANCE.md](../../devices/fnirsi-dla/docs/PERFORMANCE.md). Logica installs a downloaded package with
  "Update firmware…", then "Choose a file…"; Logica 0.5.0 and later can also download it there.
- **It has run on two analysers only.** One is a DLA-32 Plus. The other is one DLA-16 Plus, which its
  owner tested on 2026-12-29 with a trial build ([what that showed](#on-a-dla-16-plus)).
- **Writing the FPGA's flash through Logica's bootloader has run on that DLA-32 Plus only.**
  Installing the firmware needs that write.
- **A power cut during an update was tried twice,** on that DLA-32 Plus with Logica 0.4.0: the cable was
  pulled when the FPGA image began to be written, and at about half of it. Both times the analyser waited
  in the bootloader, and the same update then went through. Not tried: a power cut while the
  microcontroller's firmware or the bootloader's record of it is written, and during a start.
- **Parts of what follows have not run on a device.** "On a device"
  below means that DLA-32 Plus. "Not run on a device" means tested on a computer only, against a
  simulation or a stand-in.

## What it is

Three parts:

- **Logica's bootloader** replaces FNIRSI's bootloader in the analyser's microcontroller. You
  install it yourself, once, with the case open.
- **The firmware** for that microcontroller.
- **A design for the FPGA**, the chip that samples the inputs.

The firmware and the FPGA design belong together in one file. Logica writes both after you
confirm.

## What it does, and what is different

As with FNIRSI's firmware, a capture can be sent to the computer while it runs (Stream), at these
rates:

| Channels | Up to |
|---|---|
| 1 or 2 | 1 GS/s |
| 3 or 4 | 500 MS/s |
| 5 to 8 | 250 MS/s |
| 9 to 16 | 125 MS/s |
| 17 to 32 | 50 MS/s |

The lower rates are the same as with FNIRSI's firmware, down to 1 MS/s. On a device these rates
ran with a test pattern made inside the FPGA. **Real signals were checked on 2026-12-29,** with a
trial build and changing signals on all 32 inputs: 10 seconds at each rate of the table, and at 200
and 100 MS/s. No sample was dropped, and no edge was wrong in the parts that were compared.

The FPGA design of 0.1.1 is built from the same sources as 0.1.0's, so what the design does is measured
here on 0.1.0.

**The package of 0.1.0 ran on 2026-12-30 and 31** on the DLA-32 Plus, installed with Logica 0.4.0, with
changing signals:

- **8 seconds at each rate of the table and 3 seconds at ten lower ones:** no sample was dropped, and no
  edge was wrong on the inputs that were compared, 31 at 32 channels.
- **12 hours in a row:** 4.5 hours of 32 channels at 50 MS/s, 2 hours of 8 at 250 MS/s, 1 hour of 16 at
  125 MS/s, 45 minutes each of 4 at 500 MS/s and 2 at 1 GS/s, and 3 hours of 363 short captures with
  changing settings. No drop was reported and no fault found on the inputs that were compared, which were
  31 at 32 channels and one at 2 channels.
- **10 of 10 cold starts** were right, and the analyser was ready after 4.2 to 4.3 seconds.

**A trial build with the code of 0.1.1 ran on 2026-12-31 and 2027-01-01** on the same analyser:

- **4 hours 22 minutes of captures** in seven modes, with an output changed every 100 ms: 157,405
  changes, each seen on the pin, and 1.46 trillion edges compared, none wrong, no drop.
- **Triggers:** 2,480 of 2,480 random ones and 321 of 321 on UART, SPI and I2C fired where they had to.
- **The cable pulled during a capture** with two outputs on: the capture ended, the outputs were off,
  and after plugging in again the analyser captured right.
- **Not tried:** a Mac that goes to sleep during a capture, and a block of samples really lost inside
  an analyser.

What is different:

| | State |
|---|---|
| Capture on USB 3 only. On a USB 2 port the analyser cannot capture, and the app says why | The reason it gives has not run on a device |
| **The threshold can be chosen from -5.1 V to +5.1 V.** It is 1.6 V when none is chosen. On a DLA-16 Plus this needs Logica 0.5.0 or later ([how well it is known there](#on-a-dla-16-plus)). For 1.8 V logic choose about 0.9 V, for 5 V logic about 2.5 V. FNIRSI's firmware takes -5 V to +5 V. **Set it near the middle of the signal:** with many inputs switching at once and the threshold set close to the signal's low or high level, short extra pulses can appear | With a 3.3 V signal on all inputs, thresholds from 0.9 to 2.0 V gave every edge right; 0.5, 2.5 and 2.9 V gave extra short pulses, and no edge was missing. On the DLA-32 Plus, the voltages were measured on one input of one analyser. From 0.2 V to 3.1 V take a chosen threshold as right to about 0.05 V. Below and above that it is calculated and not yet checked against a wire, so how far it is off is not known. The other inputs of that analyser were tested with 0 V and 3.3 V only; for the DLA-16 Plus see below |
| Trigger: up to 16 levels, with 32 samples kept from before it, at every rate, also with 1 or 2 channels at 1 GS/s | With the package of 0.1.0 and real signals: 208 of 208 captures right with 1 and 2 channels at 1 GS/s, 39 of 39 with 4 to 32 channels at up to 500 MS/s, and 72 of 72 at 1 to 5 MS/s. Several levels in turn started at the last one in 24 of 24. On a busy signal an earlier match can lie in the 32 samples before the trigger. Firmware after 0.1.0 has a design without this, not yet checked on a device: when the trigger fires right after the capture starts, fewer than 32 samples are before it |
| PWM outputs: set between captures; with firmware after 0.1.0 and Logica 0.5.0 or later also during one. With 0.1.0 a change asked for during a capture is refused with the reason, and is not made afterwards. They go off by themselves when nothing reaches the analyser: after about 4 s while it is idle, **after about 7 s during a capture**, longer than the 5 s meant (5 s in the firmware after 0.1.0) | On that DLA-32 Plus on 2026-12-31: 1 Hz to 20 MHz and 0 to 100 %, each alone and all four, also beside captures at 32 channels 50 MS/s and 2 channels at 1 GS/s; off after a frozen or killed program, one try each during a capture ([what ran](../../firmware/application/README.md#the-pwm-outputs-on-a-device-2026-12-31)). Changed during a capture on 2026-12-31 with a trial of the next firmware: 8,190 changes in captures of 60 s, each seen on the pin and no edge of the capture wrong; off 5 s after a frozen or killed program ([what ran](../../firmware/application/README.md#the-outputs-while-a-relay-runs)). Not tried: pulling the cable with an output on, a computer that really sleeps, setting them from Logica's window, and changes during a capture on a DLA-16 Plus. On one DLA-16 Plus with a trial build they switched on and off as asked and were off after unplugging |
| Trigger: up to 16 levels, with 32 samples kept from before it, at every rate, also with 1 or 2 channels at 1 GS/s | With the package of 0.1.0 and real signals: 208 of 208 captures right with 1 and 2 channels at 1 GS/s, 39 of 39 with 4 to 32 channels at up to 500 MS/s, and 72 of 72 at 1 to 5 MS/s. Several levels in turn started at the last one in 24 of 24. On a busy signal an earlier match can lie in the 32 samples before the trigger when it fires right after the start ([#491](https://github.com/felix-homelab/logica/issues/491)) |
| PWM outputs: set between captures; with firmware 0.1.1 and Logica 0.5.0 or later also during one. With 0.1.0 a change asked for during a capture is refused with the reason, and is not made afterwards. They go off by themselves when nothing reaches the analyser: after 5 s with 0.1.1; with 0.1.0 after about 4 s while it is idle and **about 7 s during a capture** | With 0.1.0 on that DLA-32 Plus on 2026-12-31: 1 Hz to 20 MHz and 0 to 100 %, each alone and all four, also beside captures at 32 channels 50 MS/s and 2 channels at 1 GS/s ([what ran](../../firmware/application/README.md#the-pwm-outputs-on-a-device-2026-12-31)). With the trial build of 0.1.1's code: 157,405 changes during captures, each seen on the pin and no edge wrong; off 5 s after a frozen or killed program, and off when the cable was pulled during a capture; one change from Logica's window ([what ran](../../firmware/application/README.md#the-outputs-while-a-relay-runs)). Not tried: a computer that really sleeps during a capture, and changes during a capture on a DLA-16 Plus. On one DLA-16 Plus with a trial build they switched on and off as asked and were off after unplugging |
| **A wire above about 2 V while the analyser starts can leave its input stuck HIGH,** also with 2.5 V logic. The start takes about 4 seconds from plugging in. Do not count on it to clear by itself or with the first signal: plug the analyser in again with that wire off or at 0 V ([#449](https://github.com/felix-homelab/logica/issues/449)) | Plugged in with one input of one DLA-32 Plus at a level: at 0 V free 2 of 2 times, at 1.2 V free 3 of 3, at 2.5 V stuck the one time it was tried. 3.3 V was tried by restarting only the FPGA: stuck 3 of 3. A fast signal freed a stuck input within about half a second in 4 of 6 tries. One input of the DLA-16 Plus was stuck once after plugging in and free after the next time, with its wire at 0.03 V |
| Dropped samples are counted and shown in the capture | On a device with the test pattern. With real signals none was dropped |

What is missing:

- Buffer mode (capture into the analyser's own memory, then download).
- Capture on USB 2.
- A test of the DLA-16 Plus's package: only a trial build has run on that model, on one analyser
  and with another bootloader ([below](#on-a-dla-16-plus)). The package needs Logica 0.4.0 or later.
  Logica refuses a package made for the other model, and for one made for the DLA-16 Plus the dialog
  says what was tried. Logica 0.4.0 also asks you there to tick that you understand; later versions
  do not.
- FNIRSI's software, which does not work with this firmware.

### On a DLA-16 Plus

One DLA-16 Plus, tested by its owner on 2026-12-29. **It ran a trial build (firmware 0.0.204), not the
release's package, and another bootloader, not Logica's.** What it showed:

- All 16 inputs are in the right order.
- Each rate of the table up to 16 channels for 10 seconds: no sample was dropped and no edge was missing, with
  signals on up to four inputs.
- The trigger was right in 40 of 40 captures, also with 2 channels at 1 GS/s.
- It started right in ten of ten cold starts. In an earlier start one input that had a wire on it stayed
  HIGH until the analyser was plugged in again
  ([#449](https://github.com/felix-homelab/logica/issues/449)).
- At the setting used then, an input switched at about 0.9 V.

The threshold can be chosen from -5.1 V to +5.1 V with Logica 0.5.0 or later; with 0.4.0 it
stays at about 0.9 V. It rests on a measurement on one input of that analyser, at 0.99, 1.66 and
2.01 V, taken with a test board and not with a multimeter. Every other voltage is calculated: below
0.99 V, above 2.01 V, and above 2.54 V, where the other sign of the setting is used and the
DLA-32 Plus's line stands in. How far off those are is not known. The choice itself has not run on a
DLA-16 Plus.

It does not show how Logica's bootloader, the package or the update from the app do on this model.
[The measurements](../../gateware/fast/README.md#on-a-dla-16-plus-2026-12-29).

## What it takes

**Logica's bootloader.** Logica does not install it and does not offer to. Read this first; the app
says the same where it offers the firmware:

- Installing it erases FNIRSI's bootloader for good. FNIRSI's own updater does not work on this
  analyser again; FNIRSI's firmware is put back with Logica, from FNIRSI's file.
- The case has to be opened, and two settings of the chip have to be right (64 KB + 64 KB of
  memory, download pin PA13). If they are not, the firmware does not start, or starts late.
- One file for the DLA-16 Plus and the DLA-32 Plus. So far it has been installed on a DLA-32 Plus. As
  with all of Logica, there is no warranty.

It is written through the chip's factory bootloader (button SW4 inside the case) with WCH's tool,
WCHISPStudio. Choose "RAMX 64KB + ROM 64KB" for the memory allocation and "Download Cfg Pin PA13"
for the download pin; the tool's defaults are wrong for this board. That also erases FNIRSI's
firmware, so the analyser then waits in the new bootloader. The image is in the release
[DLA bootloader 0.1.1](https://github.com/felix-homelab/logica/releases/tag/dla-bootloader-v0.1.1),
and [the bootloader's README](../../firmware/bootloader/README.md#on-a-device) says how it was
installed on a device.

**Version 0.1.0 of the bootloader cannot write the FPGA's flash.** Logica's firmware with its FPGA
design needs version 0.1.1 or later. With 0.1.0 the app refuses such an update before it writes anything.
To replace it, choose **Update firmware…** and the file of the newer bootloader, and keep the
analyser plugged in until the app is done: a power cut in that moment can leave it without a
bootloader, and the way back needs the case open.

**On Windows the analyser needs the WinUSB driver, and you may have to set it more than once.** Where
FNIRSI's software is installed, Windows can give the analyser WCH's driver (CH375) again when it
first starts in Logica's bootloader, and again when it first runs Logica's firmware. Seen on a
DLA-32 Plus with both, and on a DLA-16 Plus with the firmware. Logica cannot open the analyser until
you switch the driver back ([set up](../../devices/fnirsi-dla/README.md#set-up)); the firmware is not
damaged.

## Installing and updating from the app

You need the package for your model from the
[list of DLA firmware releases](https://github.com/felix-homelab/logica/releases?q=dla-firmware): the
`.fw` file, `logica-dla32-X.Y.Z.fw` or `logica-dla16-X.Y.Z.fw` (in 0.1.0 the second is named
`logica-dla16-0.1.0-experimental.fw`). Logica 0.5.0 and later can download it for you in the update
dialog; with an older Logica, download the file yourself. No release of Logica carries a package.

1. Download FNIRSI's firmware file for your model from FNIRSI's site and keep it. It is the way
   back.
2. Plug the analyser into a USB 3 port. Close FNIRSI's software.
3. In the analyser's panel, choose **Update firmware…**. An analyser that waits in the bootloader
   has the same button on the start screen.
4. Choose **Download firmware X.Y.Z** (Logica 0.5.0 and later), or **Choose a file…** and the
   package. Nothing is written yet.
5. Read what the dialog shows: what would be written, and before Logica's firmware replaces
   FNIRSI's, these points:
   - It has run on one DLA-32 Plus only. With a package for the DLA-16 Plus, the dialog says instead
     what was tried on that model.
   - It has no Buffer mode: a capture is sent to the computer while it runs.
   - It captures on USB 3 only. On a USB 2 port the analyser cannot capture.
   - The threshold can be chosen, from -5.1 V to +5.1 V.
   - FNIRSI's own software does not work with it.
   - The way back is FNIRSI's firmware file for your model. Download it from FNIRSI's site before
     you start.
6. Choose **Update the firmware**. **Keep the analyser plugged in until the update has finished.**
   Writing the FPGA image is the longest part; in a test on a DLA-32 Plus the bootloader wrote one in 18 seconds.
7. When the dialog says it is done, choose **Close**. The analyser restarts and is listed again.

If the analyser does not have Logica's bootloader, nothing is written, and the app says so.

Updating later is the same. Logica never starts an update by itself, and it checks no signature on
a file you choose yourself.

### When there is newer firmware

Logica 0.5.0 and later ask GitHub for new DLA firmware: at start and once a day, and when you
press **Check now** in the settings. Older versions do not; look in the list of releases. When your DLA-32 Plus or
DLA-16 Plus runs an older version of Logica's firmware, a line at the top says so, with **What is
new**, **Download…** and **Not this version**. An analyser with FNIRSI's firmware gets no such line.

**Download…** fetches the package for your model, checks that it is the signed file and shows what
it would write; nothing is written until you choose **Update the firmware**. The same download is
in the dialog of **Update firmware…**. A package that needs a newer Logica is not downloaded: update
Logica first. A download that is cut short or does not fit is thrown away, and the dialog says why.

Logica uses only a published release whose description is signed with the maintainer's key, which
is part of the app. Anything else is refused, and **Check now** says why. The request carries
nothing about you, your analyser or its serial number; GitHub sees what any web request shows,
such as your internet address. The switch **Check for updates** in the settings turns it off.

## Going back to FNIRSI's firmware

Choose **Update firmware…**, then **Choose a file…**, and pick FNIRSI's `.bin` file for your model.
FNIRSI's FPGA image goes back with it. The file does not say which model it is for, so check that
it is the DLA-32 Plus one.

- **Putting back FNIRSI's firmware and FPGA image over ours has run on a device, with a bench
  tool** (2026-12-26): both were written from FNIRSI's 1.1 file and the analyser captured right,
  then ours was written back and captured right too.
- **It has not been done from the app.**
- **FNIRSI's bootloader cannot be put back**, ever.

## When something goes wrong

Most of this has not happened or been tried on a device.

| What you see | What to do |
|---|---|
| "The update stopped" | The bootloader starts only firmware that was written whole and checked. If the analyser is listed as waiting for firmware now, plug it in again if it was unplugged and run the update again. If the button **Try again** is greyed out, close the dialog and choose **Update firmware…** once it is listed |
| The analyser is not listed | Wait half a minute, then unplug it and plug it in. Close other programs that use it. On Windows, check the WinUSB driver: the first start of new firmware can change it |
| "incompatible driver is installed for this device", or "Another driver is installed for the analyser" | Windows gave it another driver. Switch it to WinUSB ([set up](../../devices/fnirsi-dla/README.md#set-up)). |
| One input stays HIGH, whatever its wire does | Its wire was probably above about 2 V while the analyser started. Unplug the analyser, take that wire off or bring it to 0 V, and plug it in again. Leave the wire so for about 4 seconds |
| "Waits for firmware" | It is in the bootloader. Choose **Update firmware…** |
| "Cannot capture yet", and it says to update Logica | The analyser's firmware is from after this version of Logica. Install the newest Logica; the analyser stays as it is |
| "Needs a firmware update" | The FPGA design is silent or does not fit the firmware. Unplug and plug in first; if it stays, update the firmware |
| "Cannot capture yet", and its FPGA design did not answer | Unplug it and plug it in again. The firmware needs no update |
| "Cannot capture yet", on USB 2 | Use a USB 3 port and cable, then plug the analyser in again |
| It does not answer after the computer slept | Unplug it and plug it in |
| "The flash with the FPGA image (U38) reads as empty", or the update is refused for this | The flash sleeps. Unplug the analyser, plug it in again, and run the update again |

**When the case has to be opened:** when the analyser stays unlisted after plugging it in again, on
another port and cable and with the driver checked. The button SW4 then starts the chip's factory
bootloader, and Logica's bootloader can be written again with WCHISPStudio as above. SW4 bringing
up the factory bootloader has been seen on a device. A power cut while the app replaces the
bootloader itself can lead here.

A firmware that hangs is meant to end in the bootloader by the watchdog, a timer that restarts the
chip. That was tried once on a device, with a firmware made to hang for it, and worked.

## The status light

This is the light of Logica's FPGA design. The owner of one DLA-16 Plus saw orange, white and purple as
listed (2026-12-29); **the other states were checked in simulation only.** With power but no computer it keeps the orange it starts with.

| Light | Meaning |
|---|---|
| Orange, steady | Just started |
| White | Ready |
| Yellow | On USB 2, cannot capture |
| Blue, blinking | Waiting for the trigger |
| Purple | Capturing |
| Red for about 0.3 s | Samples were dropped |
| Red, steady | Fault: the design's memory did not start, or the design has nothing to offer |

## The serial number

The analyser has a serial number of ten digits, computed from the chip's ID. An analyser that ran
an earlier test firmware, which showed 16 characters, appears once as a new device. While it waits
in the bootloader it has another number, the same on every unit. The ten digits have not run on a
device.

## More

- [The firmware](../../firmware/application/README.md), with what ran on a device.
- [The update package](../../devices/fnirsi-dla/docs/package.md).
- [Decision 0019](../adr/0019-standalone-start-and-updates.md), with what is built.
- [Where the project stands](../progress.md).
