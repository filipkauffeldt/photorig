#!/usr/bin/env bash
# Signs every package in a feed folder with a throwaway key, as the Release workflow signs with the
# release key, writes latest.json for them and signs that too.
#
# Usage: sign-feed.sh <folder> <version> <private key file>
set -euo pipefail

folder="$1"
version="$2"
private_key="$3"

sign() {
  CARGO_PACKAGER_SIGN_PRIVATE_KEY="$private_key" CARGO_PACKAGER_SIGN_PRIVATE_KEY_PASSWORD="" \
    cargo packager signer sign "$1"
}

for package in "$folder"/photorig-*; do
  case "$package" in
    *.sig) ;;
    *) sign "$package" ;;
  esac
done
"$(dirname "$0")/python.sh" "$(dirname "$0")/write-feed.py" "$folder" "$version" "http://127.0.0.1:${FEED_PORT:-8765}"
sign "$folder/latest.json"
