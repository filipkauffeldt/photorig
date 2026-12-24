#!/usr/bin/env bash
# Builds this checkout's packages with photorig-update's test-feed feature, which lets a release
# build take PHOTORIG_TEST_UPDATES and PHOTORIG_UPDATE_SELF_TEST. Only the update test runs this;
# the packages that ship never have the feature. cargo-packager rebuilds the app with its
# beforePackagingCommand, so that is where the feature has to go. Only the release and PhotoRig
# Dev update themselves, so this packages whichever PHOTORIG_CHANNEL says.
set -euo pipefail

case "${PHOTORIG_CHANNEL:-}" in
  release | dev) packaging/set-channel.sh "$PHOTORIG_CHANNEL" ;;
  *)
    echo "Set PHOTORIG_CHANNEL to release or dev: no other channel updates itself." >&2
    exit 1
    ;;
esac

manifest=crates/app/Cargo.toml
plain='beforePackagingCommand = "cargo build -p photorig-app --release --locked"'
with_feature='beforePackagingCommand = "cargo build -p photorig-app --release --locked --features photorig-update/test-feed"'

grep -qxF "$plain" "$manifest"
sed -i.plain "s|^$plain\$|$with_feature|" "$manifest"
rm "$manifest.plain"
grep -qxF "$with_feature" "$manifest"
