> It needs a DLA-32 Plus or DLA-16 Plus with Logica's bootloader 0.1.1. The MCU firmware is one image
> for both; only the FPGA design differs per model, so there are two packages. Installing that bootloader
> erases FNIRSI's bootloader for good. The firmware has run on two analysers, and there is no
> warranty.
> [Read the firmware's page](https://github.com/felix-homelab/logica/blob/main/docs/user/dla-firmware.md)
> before you use these files.
>
> **DLA-16 Plus:** a trial build from before the first release ran on one, with another bootloader,
> tested by its owner. This release's own package has not run on a DLA-16 Plus. It needs Logica 0.4.0
> or later.

This is the firmware and the FPGA design for the analyser, not the Logica app. The app is in the
releases named "Logica". Install the `.fw` file with Logica 0.3.1 or later: "Update firmware…",
then "Choose a file…". Logica 0.5.0 and later can also download it there; changing
the PWM outputs during a capture needs Logica 0.5.0 or later too.

**Known limit:** a wire above about 2 V while the analyser starts can leave its input stuck HIGH, also
with 2.5 V logic. Do not count on it to clear by itself or with the first signal. Plug the analyser in
again with that wire off or at 0 V ([#449](https://github.com/felix-homelab/logica/issues/449)).

**Threshold:** set it near the middle of the signal. With many inputs switching at once and the threshold
set close to the signal's low or high level, short extra pulses can appear.

**Power cuts during an update:** tried twice, at the start and at about half of writing the FPGA image.
Both times the same update then went through. Not tried: while the MCU firmware or the bootloader's record
of it is written, and during a start.
