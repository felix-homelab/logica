> **Experimental. It needs a DLA-32 Plus or DLA-16 Plus with Logica's bootloader 0.1.1.**
> Installing that bootloader erases FNIRSI's bootloader for good. The firmware has run on one
> analyser only, and there is no warranty.
> [Read the firmware's page](https://github.com/felix-homelab/logica/blob/main/docs/user/dla-firmware.md)
> before you use these files.
>
> **DLA-16 Plus, the files named `experimental`:** this firmware has never run on a DLA-16 Plus. It
> was built from the same sources as the DLA-32 Plus one and tested only on a DLA-32 Plus. It needs
> Logica 0.4.0 or later.

This is the firmware and the FPGA design for the analyser, not the Logica app. The app is in the
releases named "Logica". Install the `.fw` file with Logica 0.3.1 or later: "Update firmware…",
then "Choose a file…".
