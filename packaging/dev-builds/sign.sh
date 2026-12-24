#!/usr/bin/env bash
# Signs the files that <folder>/list.json names and has no signature for, then the list itself,
# and writes <folder>/dev-list.json, which holds both. The key is in
# CARGO_PACKAGER_SIGN_PRIVATE_KEY and _PASSWORD. Nothing it signs is run.
#
# Usage: packaging/dev-builds/sign.sh <folder>
set -euo pipefail

folder="$1"
list="$folder/list.json"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

sign() {
  cargo packager signer sign "$1" >/dev/null
  tr -d '\r\n' <"$1.sig"
  rm "$1.sig"
}

unsigned=$(jq -r '[.main, .pull_requests[].build][] | select(. != null) | .files[]
  | select(.signature == "") | .name' "$list" | tr -d '\r')
for name in $unsigned; do
  signature=$(sign "$folder/files/$name")
  jq -c --arg name "$name" --arg signature "$signature" \
    '(.. | objects | select(.name? == $name)).signature = $signature' "$list" >"$work/list.json"
  cp "$work/list.json" "$list"
done

# The list can be too long to pass as an argument.
base64 <"$list" | tr -d '\r\n' >"$work/list.b64"
signature=$(sign "$list")
jq -nc --rawfile list "$work/list.b64" --arg signature "$signature" \
  '{list: $list, signature: $signature}' >"$folder/dev-list.json"
