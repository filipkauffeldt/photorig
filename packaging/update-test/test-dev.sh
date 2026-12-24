#!/usr/bin/env bash
# Installs the older PhotoRig Dev and switches it to the newer build of main through a local signed
# list (dev-switch.sh).
#
# Usage: test-dev.sh <macos|windows|appimage|rpm> <feed folder> <older package> <older commit>
#        <newer commit> <public key file>
set -euo pipefail

kind="$1"
feed="$2"
older_package="$3"
older="$4"
newer="$5"
public_key="$6"
helpers="$(cd "$(dirname "$0")" && pwd)"
source "$helpers/feed-server.sh"
start_feed_server "$feed" 0.0.0-dev "$public_key" dev-list.json
work=$(mktemp -d)

listed_for() {
  local matches=("$feed"/dev-builds-*/photorig-dev-main-*-"$1")
  echo "${matches[0]}"
}

case "$kind" in
  macos)
    mkdir "$work/Applications" "$work/dmg"
    hdiutil attach -nobrowse -readonly -mountpoint "$work/dmg" "$older_package"
    cp -R "$work/dmg/PhotoRig Dev.app" "$work/Applications/"
    hdiutil detach "$work/dmg"
    installed="$work/Applications/PhotoRig Dev.app/Contents/MacOS/photorig-dev"
    "$helpers/dev-switch.sh" "$installed" "$(listed_for mac-arm64.app.tar.gz)" "$older" "$newer" "$work"
    codesign --verify --deep --strict "$work/Applications/PhotoRig Dev.app"
    ;;
  windows)
    MSYS_NO_PATHCONV=1 "$older_package" /S
    installed="$LOCALAPPDATA/PhotoRig Dev/photorig-dev.exe"
    "$helpers/dev-switch.sh" "$installed" "$(listed_for win-x64.exe)" "$older" "$newer" "$work"
    grep -qaE "photorig-build:[0-9]+:main:$newer:" "$installed"
    ;;
  appimage)
    installed="$work/PhotoRigDev.AppImage"
    cp "$older_package" "$installed"
    chmod 755 "$installed"
    listed="$(listed_for linux-x86_64.AppImage)"
    "$helpers/dev-switch.sh" "$installed" "$listed" "$older" "$newer" "$work"
    cmp "$installed" "$listed"
    ;;
  rpm)
    # As test-rpm.sh does it: in a Fedora container, as root, with no one to answer pkexec. The
    # newer build's version sorts below the older one's, so this is a downgrade to rpm.
    listed="$(listed_for linux-x86_64.rpm)"
    listed="${listed#"$feed/"}"
    docker run --rm --network host \
      -v "$helpers:/helpers:ro" -v "$(cd "$feed" && pwd):/feed" \
      -v "$(cd "$(dirname "$older_package")" && pwd):/packages:ro" \
      -e PHOTORIG_TEST_UPDATES -e PHOTORIG_UPDATE_SELF_TEST_AS_ROOT=1 \
      -e OLDER_RPM="$(basename "$older_package")" -e LISTED="$listed" \
      -e OLDER="$older" -e NEWER="$newer" \
      fedora:latest bash -euo pipefail -c '
        dnf install -y --setopt=install_weak_deps=False "/packages/$OLDER_RPM" >/dev/null
        /helpers/dev-switch.sh /usr/bin/photorig-dev "/feed/$LISTED" "$OLDER" "$NEWER" /tmp
        test "$(rpm -q --qf "%{VERSION}" photorig-dev)" = "0.0.0~dev.g${NEWER::7}"'
    ;;
  *)
    echo "Unknown kind $kind" >&2
    exit 1
    ;;
esac
echo "PhotoRig Dev switch test passed ($kind)."
