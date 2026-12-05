# Saleae Logic Pro 16: hardware

What is known about the device itself, with the source for each fact.

## Board

- The USB interface chip is a **Cypress CYUSB3014-BZXI (FX3)**; the vendor software carries the
  firmware and the FPGA bitstreams the device needs (sigrok wiki, "Saleae Logic Pro 16",
  documentation prose).
- The device enumerates at **USB 3.0 SuperSpeed, 5 Gb/s** (our own reading of the link speed from
  the system; our own descriptor probe).
- It is bus powered: the configuration descriptor's `bmAttributes` is 0x80 and
  `bMaxPower` is 100 (2 mA units, so 200 mA).

The board itself was not opened. There is no photo, no part tracing and no dump in this
repository.

## USB interface

One vendor-specific interface, alternate setting 0, with three bulk endpoints; the data endpoint
has a USB 3 burst of 16 packets (16 KiB per service interval). The full descriptor facts are in
[PROTOCOL.md](PROTOCOL.md).

## FPGA and bitstream

The FPGA is configured by the host: the vendor app uploads a bitstream every time it connects
(measured: 410 sections, about 2.29 s) and the device streams samples only after that. The
bitstream is Saleae's. No bitstream, no part of one and no disassembly is in this repository, and
none was read; the [clean-room rule](../../../docs/development/clean-room.md) allows a read-out
only for the maintainer's own firmware and gateware work, and the agent did not do it.

## Calibration

The vendor app keeps a per-device calibration file on the host as JSON (voltage ranges and ADC
gain/offset registers, written by the software after reading the device). On this machine it is
under the app's application-support folder and is named with the decimal device id. It is user
data and is not committed; how the device delivers those values is not known.

## Inputs

From Saleae's data sheet (DOC_620-00013): 16 channels, each digital and analog; input range
-10 V to +10 V (absolute maximum +/-25 V); input impedance 2 MOhm || 10 pF; 12-bit ADC at
4.88 mV per LSB; digital bandwidth 100 MHz; analog bandwidth 5 MHz at 50 MS/s; selectable digital
thresholds of 0.6, 0.9 and 1.65 V (the enabled threshold on the device observed here was 1.2 V in
the app's saved settings).

## Not studied

- The boards, their part markings and the wiring between the FX3 and the FPGA.
- The firmware or the bitstream (see above).
- What the FPGA does with the samples and how the stream is framed.
