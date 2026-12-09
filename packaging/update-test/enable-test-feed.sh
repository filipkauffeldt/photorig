#!/usr/bin/env bash
# Builds this checkout's packages with photorig-update's test-feed feature, which lets a release
# build take PHOTORIG_TEST_UPDATES and PHOTORIG_UPDATE_SELF_TEST. Only the update test runs this;
# the packages that ship never have the feature. cargo-packager rebuilds the app with its
# beforePackagingCommand, so that is where the feature has to go.
set -euo pipefail

manifest=crates/app/Cargo.toml
plain='beforePackagingCommand = "cargo build -p photorig-app --release --locked"'
with_feature='beforePackagingCommand = "cargo build -p photorig-app --release --locked --features photorig-update/test-feed"'

grep -qxF "$plain" "$manifest"
sed -i.plain "s|^$plain\$|$with_feature|" "$manifest"
rm "$manifest.plain"
grep -qxF "$with_feature" "$manifest"
