---
name: logica-firmware
description: Build the DLA application firmware image, check its size against the limit, run its unit tests and follow the install rules. Use for "build the firmware", "firmware image size", "install firmware".
---

# Application firmware (`firmware/application`, crate `logica-dla-firmware`)

Everything committed is our own code under Apache-2.0. Vendor firmware is never committed or
pasted anywhere; an assistant works from the facts the maintainer wrote down, not from a study of
vendor binaries (`docs/development/clean-room.md`).

## Build and size

```
cargo build -p logica-dla-firmware --profile firmware --target riscv32imac-unknown-none-elf
node scripts/firmware-image.mjs target/riscv32imac-unknown-none-elf/firmware/logica-dla-firmware --limit 61440 --symbols
```

- Limit **61,440 bytes**. Code above 64 KiB runs several times slower on this board and the link
  fails above it. The image is built for speed on purpose (built for size, the relay lost
  throughput); the README says the current size. Report the new size and CRC-32 the script prints.
- Build it on this Mac: it takes 2 seconds, and the emulator half of what it takes on the build server.
  The image is the same byte for byte on both.
- To write the flashable file: add `--bin firmware.bin` (a bench file, never committed).
- The bootloader is a different crate: `cargo build -p logica-dla-bootloader --profile firmware
  --target riscv32imac-unknown-none-elf`, then `node scripts/firmware-image.mjs <elf> --limit 4096`.
  Its version is in `firmware/bootloader/Cargo.toml`, its changelog beside it; a change to its image
  changes both. Only the maintainer installs it.

## Tests

`cargo test -p logica-dla-firmware` runs the portable logic on the computer (the chip-only part is
empty there). The commands and their bytes are in the head of `firmware/application/src/commands.rs`;
the wire format is shared with the host in `devices/fnirsi-dla/protocol`, so change both sides and
their tests together. Update `firmware/application/README.md` (size, behaviour) in the same PR.

## Install rules

- Install only through our bootloader, only by the maintainer, or by an assistant after the
  maintainer said yes for **that one installation** in the current conversation. Ask, name the image,
  its size and CRC-32 and what changed, and wait. A yes covers that image only. Batch firmware
  changes so installs are rare.
- Never touch the bootloader image or its commands (`dla_boot enter/leave/restart`, `dla_fw
  bootloader`) without that yes either; if the firmware does not answer, the analyser needs the case
  opened and SW4; stop and tell the maintainer.
- With a yes, the steps are in the README, "Installing it": `firmware-image.mjs ... --bin
  firmware.bin`, then `cargo run -p logica-fnirsi-dla --example dla_boot -- enter --write`, `install
  firmware.bin --kind ours --write`, `leave --write`, `restart --write`. Check afterwards with
  `dla_fw describe` and record date, size and CRC-32 in the README.
- Not while a soak runs (`logica-soak`).
