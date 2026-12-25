# ADR 0023: The DLA's firmware has USB names of its own, and later an ID

Status: accepted (the maintainer's decision of 2026-12-25, issue #326). The names are built; the ID
waits for pid.codes.

## Context

Our firmware and bootloader report WCH's USB ID `1a86:5537`, as FNIRSI's firmware does, and until
now no name. Other makers use the same ID, among them for the WeAct Studio Logic Analyzer V2. A
computer cannot tell them apart by it, and Logica opened one of those for a DLA (#325). An ID of our
own needs a number assigned to us; names do not.

## Decision

- **The firmware reports a manufacturer and a product name**, "Logica" and "Logica DLA-32 Plus", on
  USB 2 and USB 3. The model is the analyser's own; one the firmware does not know is "Logica DLA".
  The ID, the version and the serial number stay.
- **Logica finds a DLA by the ID and the names**: WCH's, ours, or none. The manufacturer decides where
  it is known, the product where only that is, as on Windows. Any other name is another maker's
  device, which is not opened.
- **The bootloader keeps its descriptors**, without names, until it needs an update for another
  reason: replacing it is not safe against a power cut. So its constant is not touched, and the
  firmware has a descriptor of its own.
- **An ID of our own comes after pid.codes has accepted the request** (#326), for the firmware first.
  Its numbers are in no image and no merged code before that. Logica then accepts the old ID and the
  new one. This replaces the third answer in ADR 0019, that a release keeps WCH's ID, once it is so.

## Consequences

- An analyser that changes from the firmware to the bootloader and back changes its names on the way.
  Whatever follows it must not expect the same ones.
- Logica 0.1.0 and 0.2.0 go by the ID alone and find a named analyser as before. A build that looks at
  names (#325) and is from before this decision takes "Logica" for another maker and does not list the
  analyser. No release is such a build if both changes are in the same one.
- Windows binds a driver by the ID, so the names do not change which it chooses: where WCH's CH375
  driver is installed, WinUSB still has to be given to the device by hand.
- A name can be copied. It decides what is opened, not what is trusted: the driver still asks the
  device who it is.
