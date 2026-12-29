#!/usr/bin/env bash
# Puts the files of a DLA firmware release together, for both models (RELEASING.md, "DLA firmware
# releases").
#
#   make-dla-release.sh <DLA-32 Plus design> <DLA-16 Plus design> <news file> <folder>
#
# A design is the folder that scripts/gateware-build.mjs made: the bitstream and design.json. The
# folder gets for each model the package, its FPGA image and design.json, then the one firmware of
# both, the description and SHA256SUMS. The DLA-16 Plus's files are named "experimental", because
# our firmware has never run on one. It works on files only and never talks to an analyser.
set -euo pipefail

if (($# != 4)); then
  echo "usage: make-dla-release.sh <DLA-32 Plus design> <DLA-16 Plus design> <news file> <folder>" >&2
  exit 2
fi
news=$(realpath "$3")
mkdir -p "$4"
out=$(realpath "$4")
if [[ -n $(ls -A "$out") ]]; then
  echo "error: $out is not empty. Name another folder." >&2
  exit 1
fi
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cp -R "$1" "$work/dla32-design"
cp -R "$2" "$work/dla16-design"
cd "$(dirname "${BASH_SOURCE[0]}")/../.."

commit=$(git rev-parse HEAD)
version=$(sed -n 's/^version = "\([0-9.]*\)"$/\1/p' firmware/application/Cargo.toml | head -n 1)
for model in dla32 dla16; do
  design="$work/$model-design/design.json"
  if [[ $(jq -r .commit "$design") != "$commit" ]]; then
    echo "error: the design for $model is not from the commit that is checked out, $commit." >&2
    exit 1
  fi
  # a design belongs to a model by the pinned file it was built from, which is listed in it
  pins=gateware/release.json
  if [[ $model == dla16 ]]; then pins=gateware/release-dla16.json; fi
  if ! jq -e --arg pins "$pins" '[.files | keys[] | select(test("^gateware/release[^/]*[.]json$"))] == [$pins]' "$design" >/dev/null; then
    echo "error: the design for $model was not built from $pins. Are the two folders swapped?" >&2
    exit 1
  fi
done
for model in dla32 dla16; do
  design="$work/$model-design/design.json" made="$work/$model" name="logica-$model-$version"
  .github/scripts/make-dla-package.sh "$work/$model-design/$(jq -r .bitstream.name "$design")" \
    "$(jq -r .interface "$design")" "$commit" "$made" "$model"
  # the package itself says that our firmware has never run on its model, or that it has
  said=$(cargo run --locked -q -p logica-fnirsi-dla-protocol --example package -- show "$made/$name.fw")
  as=$name
  if [[ $said == *EXPERIMENTAL* ]]; then as="$name-experimental"; fi
  cp "$made/$name.fw" "$out/$as.fw"
  cp "$made/$name-fpga.bin" "$out/$as-fpga.bin"
  cp "$design" "$out/$as-design.json"
done
if ! cmp "$work/dla32/logica-dla32-$version-firmware.bin" "$work/dla16/logica-dla16-$version-firmware.bin"; then
  echo "error: the two packages do not hold the same firmware." >&2
  exit 1
fi
if cmp -s "$out/logica-dla32-$version-fpga.bin" "$out/logica-dla16-$version-experimental-fpga.bin"; then
  echo "error: both models have the same FPGA image; one of the designs is the wrong one." >&2
  exit 1
fi
cp "$work/dla32/logica-dla32-$version-firmware.bin" "$out/logica-dla-$version-firmware.bin"
node scripts/dla-release.mjs --version "$version" --commit "$commit" \
  --firmware "$out/logica-dla-$version-firmware.bin" \
  --dla32 "$out/logica-dla32-$version.fw" --dla32-fpga "$out/logica-dla32-$version-fpga.bin" \
  --dla16 "$out/logica-dla16-$version-experimental.fw" --dla16-fpga "$out/logica-dla16-$version-experimental-fpga.bin" \
  --news "$news" --out "$out/logica-dla-$version.json"
# tests count for an image by its SHA-256
(cd "$out" && sha256sum -- * >"$work/SHA256SUMS" && cp "$work/SHA256SUMS" SHA256SUMS && cat SHA256SUMS)
