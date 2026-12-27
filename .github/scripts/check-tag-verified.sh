#!/usr/bin/env bash
# Stops unless GitHub verifies the signature of the tag. An annotated tag need not be signed, and
# check-release-tag.sh cannot tell whose signature it carries; GitHub knows the registered keys.
#
# Usage: check-tag-verified.sh <tag>, with GH_TOKEN and GITHUB_REPOSITORY set
set -euo pipefail
# shellcheck source=lib.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

tag=${1?tag required}
ref=$(gh api "repos/${GITHUB_REPOSITORY}/git/ref/tags/$tag" --jq '"\(.object.type) \(.object.sha)"')
if [[ $ref != "tag "* ]]; then
  fail "the tag $tag is not annotated; release tags are made with 'git tag -s' (RELEASING.md, \"Tags\")"
  finish
fi
state=$(gh api "repos/${GITHUB_REPOSITORY}/git/tags/${ref#tag }" --jq '"\(.verification.verified) \(.tag) \(.verification.reason)"')
read -r verified name reason <<<"$state"
if [[ $verified != true ]]; then
  fail "GitHub does not verify the signature of $tag (${reason}); sign it with a key registered with GitHub (RELEASING.md, \"Tags\")"
fi
if [[ $name != "$tag" ]]; then
  fail "the signed tag behind $tag is named $name"
fi
finish
