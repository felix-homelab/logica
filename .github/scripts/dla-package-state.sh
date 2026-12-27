#!/usr/bin/env bash
# Says which DLA firmware package a release carries, from firmware/release/dla32.json (RELEASING.md,
# "The DLA's firmware package"): none without the file, candidate when a new one is to be made, which
# only a release candidate may do, or approved.
#
#   dla-package-state.sh <release tag> [repository]
set -euo pipefail

tag=$1 record=${2:-.}/firmware/release/dla32.json
if [[ ! -f $record ]]; then
  echo none
  exit
fi
state=$(jq -r '.state? // empty' "$record" 2>/dev/null) || state=
case $state in
  approved) ;;
  candidate)
    if [[ $tag != v*-rc.* ]]; then
      echo "::error::firmware/release/dla32.json asks for a new package, which only a release candidate may make; $tag is none (RELEASING.md, \"The DLA's firmware package\")" >&2
      exit 1
    fi
    ;;
  *)
    echo "::error::firmware/release/dla32.json has no state \"candidate\" or \"approved\", so it is not known which package the release carries" >&2
    exit 1
    ;;
esac
echo "$state"
