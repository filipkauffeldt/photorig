#!/usr/bin/env bash
# Builds an older and a newer PhotoRig Dev of main, and a list of the newer one signed with the
# given throwaway key: <folder>/older holds the packages to install, <folder>/feed/files what a
# server serves, laid out as the list's release. Run it after the release has been built; it repackages this checkout as Dev.
#
# Usage: build-dev-feed.sh <macos|windows|linux> <folder> <private key file>
set -euo pipefail

os="$1"
folder="$2"
private_key="$3"

export PHOTORIG_CHANNEL=dev
export PHOTORIG_BUILD=main
packaging/update-test/enable-test-feed.sh

build() {
  export PHOTORIG_BUILD_COMMIT="$1"
  export PHOTORIG_BUILD_TIME="$2"
  packaging/update-test/build-packages.sh "$os" "0.0.0-dev.g${1::7}" "$3"
}

# The newer commit's version sorts below the older one's, as a switch to another build may.
older=$(printf 'b%.0s' $(seq 40))
newer=$(printf 'a%.0s' $(seq 40))
build "$newer" 2000 "$folder/newer"
build "$older" 1000 "$folder/older"

cargo run --release --locked -p photorig-dev-publish -- \
  list "$folder/feed" main "$newer" 2000 "$folder/newer"
CARGO_PACKAGER_SIGN_PRIVATE_KEY="$private_key" CARGO_PACKAGER_SIGN_PRIVATE_KEY_PASSWORD="" \
  packaging/dev-builds/sign.sh "$folder/feed"
release="$folder/feed/files/$(jq -r .release "$folder/feed/list.json" | tr -d '\r')"
mkdir "$release"
find "$folder/feed/files" -maxdepth 1 -type f -exec mv {} "$release/" \;
cp "$folder/feed/dev-list.json" "$folder/feed/files/"
