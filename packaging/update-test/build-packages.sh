#!/usr/bin/env bash
# Builds this OS's packages at a version, with the names the Release workflow gives them (Package
# gives PhotoRig Dev's when PHOTORIG_CHANNEL is dev), into a folder: the dmg and the update archive
# on macOS, the installer on Windows, the AppImage and the rpm on Linux. Run enable-test-feed.sh
# first.
#
# Usage: build-packages.sh <macos|windows|linux> <version> <folder>
set -euo pipefail

os="$1"
version="$2"
folder="$3"

packaging/stamp-version.sh "$version"
mkdir -p "$folder"

if [ "${PHOTORIG_CHANNEL:-}" = dev ]; then
  binary=photorig-dev
  app="PhotoRig Dev"
  # What every Dev installer says; see packaging/channels/dev.toml.
  packaged=0.0.0-dev
else
  binary=photorig
  app=PhotoRig
  packaged="$version"
fi

case "$os" in
  macos)
    packaging/build-dmg.sh
    dmg="$folder/$binary-$version-mac-arm64.dmg"
    mv "target/release/${app}_${packaged}_aarch64.dmg" "$dmg"
    mount=$(mktemp -d)
    staging=$(mktemp -d)
    hdiutil attach -nobrowse -readonly -mountpoint "$mount" "$dmg"
    cp -R "$mount/$app.app" "$staging/"
    hdiutil detach "$mount"
    COPYFILE_DISABLE=1 tar --no-mac-metadata --no-xattrs --format ustar -czf \
      "$folder/$binary-$version-mac-arm64.app.tar.gz" -C "$staging" "$app.app"
    ;;
  windows)
    cargo packager -p photorig-app --release --formats nsis
    mv "target/release/${binary}_${packaged}_x64-setup.exe" "$folder/$binary-$version-win-x64.exe"
    ;;
  linux)
    LDAI_RUNTIME_FILE="$HOME/.cache/.cargo-packager/AppImage/runtime-x86_64" \
      cargo packager -p photorig-app --release --formats appimage
    rpm_version=$(echo "$version" | tr - '~')
    cargo generate-rpm -p crates/app --set-metadata "version = \"$rpm_version\""
    mv "target/release/${binary}_${packaged}_x86_64.AppImage" "$folder/$binary-$version-linux-x86_64.AppImage"
    mv "target/generate-rpm/$binary-$rpm_version-1.x86_64.rpm" "$folder/$binary-$version-linux-x86_64.rpm"
    ;;
  *)
    echo "Unknown OS $os" >&2
    exit 1
    ;;
esac
ls -l "$folder"
