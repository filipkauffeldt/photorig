#!/usr/bin/env bash
# Rewrites crates/app/Cargo.toml, which describes PhotoRig Local, so that it packages the release or
# PhotoRig Dev. Only a checkout that is about to be packaged needs it; nothing is committed. Build
# with PHOTORIG_CHANNEL set to the same channel.
#
# Usage: packaging/set-channel.sh <release|dev>
set -euo pipefail

channel="${1:-}"
case "$channel" in
  release) binary=photorig ;;
  dev) binary=photorig-dev ;;
  *)
    echo "The channel must be release or dev, not \"$channel\"." >&2
    exit 1
    ;;
esac

manifest=crates/app/Cargo.toml
grep -q '^\[package\.metadata\.packager\]' "$manifest"
sed -i.unpackaged '/^\[package\.metadata\.packager\]/,$d' "$manifest"
cat "packaging/channels/$channel.toml" >> "$manifest"
sed -i.unpackaged "/^\[\[bin\]\]/,/^path/ s/^name = \"photorig\"/name = \"$binary\"/" "$manifest"
rm "$manifest.unpackaged"
grep -q "^name = \"$binary\"" "$manifest"
