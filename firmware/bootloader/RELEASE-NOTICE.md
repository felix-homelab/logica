> Installing this bootloader erases FNIRSI's bootloader for good: an analyser cannot get it back.
> Logica does not install it and does not offer to. One file for the DLA-16 Plus and the DLA-32 Plus.
> So far it has been installed on a DLA-32 Plus.
> [What it does, what is not verified and how it was installed](https://github.com/felix-homelab/logica/blob/main/firmware/bootloader/README.md)
> are in its README; read them before you use this file.

This is the bootloader for the WCH CH569 of the FNIRSI DLA-16 Plus and DLA-32 Plus, not the
Logica app. The app is in the releases named "Logica".

- **An analyser that already runs this bootloader** takes the image from Logica: "Update
  firmware…" and this file. The bootloader replaces itself; a power cut in that moment can
  leave the analyser without a bootloader of ours, and the way back is then the chip's factory
  bootloader, with the case open.
- **An analyser with FNIRSI's bootloader** can only get it through the chip's factory
  bootloader and WCH's tool, with the case open. That erases FNIRSI's bootloader and
  application, and the chip's configuration has to be set by hand; the README says which
  settings this board needs.
