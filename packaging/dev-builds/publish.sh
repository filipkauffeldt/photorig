#!/usr/bin/env bash
# Puts a signed folder on the "PhotoRig Dev" pre-release: the new files first, then the list, then
# it removes what the list no longer names. Whoever reads in the middle finds a set that works, or
# is told to check again. It is a pre-release and never "latest", so neither the website's download
# links nor the released app's updater ever see it.
#
# Usage: packaging/dev-builds/publish.sh <folder>
set -euo pipefail

folder="$1"
tag=dev-builds

if ! gh release view "$tag" >/dev/null 2>&1; then
  gh release create "$tag" --prerelease --latest=false --target "$GITHUB_SHA" \
    --title "PhotoRig Dev" \
    --notes "Builds of main and of open pull requests, for PhotoRig Dev to update itself from. They are not releases; download PhotoRig from the latest release."
fi

shopt -s nullglob
files=("$folder"/files/*)
if [ "${#files[@]}" -gt 0 ]; then
  gh release upload "$tag" "${files[@]}" --clobber
fi
gh release upload "$tag" "$folder/dev-list.json" --clobber

named=$(
  echo dev-list.json
  jq -r '[.main, .pull_requests[].build][] | select(. != null) | .files[].name' "$folder/list.json"
)
gh release view "$tag" --json assets --jq '.assets[].name' |
  { grep -vxF -f <(printf '%s\n' "$named") || true; } |
  while read -r stale; do
    gh release delete-asset "$tag" "$stale" --yes
  done
