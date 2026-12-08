#!/usr/bin/env bash
# Builds this OS's packages at a version, with the names the Release workflow gives them, into a
# folder: the dmg and the update archive on macOS, the installer on Windows, the AppImage and the
# rpm on Linux. Run enable-test-feed.sh first.
#
# Usage: build-packages.sh <macos|windows|linux> <version> <folder>
set -euo pipefail

os="$1"
version="$2"
folder="$3"

packaging/stamp-version.sh "$version"
mkdir -p "$folder"

case "$os" in
  macos)
    cargo packager -p photorig-app --release --formats dmg
    dmg="$folder/photorig-$version-mac-arm64.dmg"
    mv "target/release/PhotoRig_${version}_aarch64.dmg" "$dmg"
    mount=$(mktemp -d)
    staging=$(mktemp -d)
    hdiutil attach -nobrowse -readonly -mountpoint "$mount" "$dmg"
    cp -R "$mount/PhotoRig.app" "$staging/"
    hdiutil detach "$mount"
    COPYFILE_DISABLE=1 tar --no-mac-metadata --no-xattrs --format ustar -czf \
      "$folder/photorig-$version-mac-arm64.app.tar.gz" -C "$staging" PhotoRig.app
    ;;
  windows)
    cargo packager -p photorig-app --release --formats nsis
    mv "target/release/photorig_${version}_x64-setup.exe" "$folder/photorig-$version-win-x64.exe"
    ;;
  linux)
    LDAI_RUNTIME_FILE="$HOME/.cache/.cargo-packager/AppImage/runtime-x86_64" \
      cargo packager -p photorig-app --release --formats appimage
    rpm_version=$(echo "$version" | tr - '~')
    cargo generate-rpm -p crates/app --set-metadata "version = \"$rpm_version\""
    mv "target/release/photorig_${version}_x86_64.AppImage" "$folder/photorig-$version-linux-x86_64.AppImage"
    mv "target/generate-rpm/photorig-$rpm_version-1.x86_64.rpm" "$folder/photorig-$version-linux-x86_64.rpm"
    ;;
  *)
    echo "Unknown OS $os" >&2
    exit 1
    ;;
esac
ls -l "$folder"
