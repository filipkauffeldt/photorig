#!/usr/bin/env bash
# Writes the package version into Cargo.toml for this build only; nothing is committed.
# Cargo.lock records the version of every workspace crate, so those entries follow it. Nothing
# else in the lock file may change, because the build after this runs with --locked.
set -euo pipefail

version="$1"

sed -i.unstamped -E "/^\[workspace\.package\]/,/^\[/ s/^version = \".*\"/version = \"$version\"/" Cargo.toml
rm Cargo.toml.unstamped
grep -q "^version = \"$version\"" Cargo.toml

cargo update --workspace
changes_besides_versions=$(git diff -U0 Cargo.lock | grep -E '^[-+][^-+]' | grep -vE '^[-+]version = ' || true)
if [ -n "$changes_besides_versions" ]; then
  echo "Stamping $version changed more than the workspace versions in Cargo.lock:" >&2
  echo "$changes_besides_versions" >&2
  exit 1
fi
