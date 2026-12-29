#!/usr/bin/env bash
# Makes the DLA firmware package from an FPGA image and the firmware of the commit that is checked
# out (devices/fnirsi-dla/docs/package.md, RELEASING.md "The DLA's firmware package").
#
#   make-dla-package.sh <fpga image> <interface> <commit the images are from> <folder> [dla32|dla16]
#
# The folder gets logica-dla32-X.Y.Z.fw, or logica-dla16-X.Y.Z.fw for the DLA-16 Plus, and both
# images beside it, X.Y.Z being the version in firmware/application/Cargo.toml. It works on files
# only and never talks to an analyser.
set -euo pipefail

if (($# < 4 || $# > 5)); then
  echo "usage: make-dla-package.sh <fpga image> <interface> <commit> <folder> [dla32|dla16]" >&2
  exit 2
fi
fpga=$(realpath "$1") interface=$2 commit=$3 model=${5:-dla32}
mkdir -p "$4"
out=$(realpath "$4")
cd "$(dirname "${BASH_SOURCE[0]}")/../.."

version=$(sed -n 's/^version = "\([0-9.]*\)"$/\1/p' firmware/application/Cargo.toml | head -n 1)
name="logica-$model-$version"
cargo build --locked -p logica-dla-firmware --profile firmware --target riscv32imac-unknown-none-elf
node scripts/firmware-image.mjs target/riscv32imac-unknown-none-elf/firmware/logica-dla-firmware \
  --limit 61440 --bin "$out/$name-firmware.bin"
cp "$fpga" "$out/$name-fpga.bin"
cargo run --locked -q -p logica-fnirsi-dla-protocol --example package -- write "$out" \
  "$out/$name-firmware.bin" "$out/$name-fpga.bin" "version=$version" "interface=$interface" "commit=$commit" "model=$model"
