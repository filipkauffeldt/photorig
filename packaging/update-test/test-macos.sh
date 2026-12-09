#!/usr/bin/env bash
# Installs the older app from its dmg into a temporary Applications folder and updates it from the
# local feed twice: first with the folder read-only, so the app falls back to saving the newer dmg
# in Downloads and opening it, then writable, so the app swaps the bundle in place and starts the
# new version.
#
# Usage: test-macos.sh <feed folder> <older dmg> <older version> <newer version> <public key file>
set -euo pipefail

feed="$1"
older_dmg="$2"
older="$3"
newer="$4"
public_key="$5"
helpers="$(dirname "$0")"
source "$helpers/feed-server.sh"
start_feed_server "$feed" "$older" "$public_key"

work=$(mktemp -d)
applications="$work/Applications"
app="$applications/PhotoRig.app"
mkdir "$applications" "$work/dmg"
hdiutil attach -nobrowse -readonly -mountpoint "$work/dmg" "$older_dmg"
cp -R "$work/dmg/PhotoRig.app" "$applications/"
hdiutil detach "$work/dmg"

bundle_version() {
  /usr/libexec/PlistBuddy -c 'Print CFBundleShortVersionString' "$app/Contents/Info.plist"
}
test "$(bundle_version)" = "$older"

echo "Read-only Applications: the app falls back to the dmg."
saved_dmg="$HOME/Downloads/photorig-$newer-mac-arm64.dmg"
rm -f "$saved_dmg"
chmod 555 "$applications"
PHOTORIG_UPDATE_SELF_TEST="$work/fallback.txt" "$app/Contents/MacOS/photorig"
chmod 755 "$applications"
"$helpers/wait-for-report.sh" "$work/fallback.txt" "opened disk image $saved_dmg" 60
cmp "$saved_dmg" "$feed/photorig-$newer-mac-arm64.dmg"
test "$(bundle_version)" = "$older"
for volume in /Volumes/PhotoRig*; do
  [ -d "$volume" ] && hdiutil detach "$volume" || true
done

echo "Writable Applications: the app replaces itself and starts the new version."
PHOTORIG_UPDATE_SELF_TEST="$work/in-place.txt" "$app/Contents/MacOS/photorig"
"$helpers/wait-for-report.sh" "$work/in-place.txt" "relaunching $app/Contents/MacOS/photorig" 60
"$helpers/wait-for-report.sh" "$work/in-place.txt" "started $newer" 120
"$helpers/wait-for-report.sh" "$work/in-place.txt" "up to date" 60
test "$(bundle_version)" = "$newer"
codesign --verify --deep --strict --verbose=2 "$app"
if ls -A "$applications" | grep -v '^PhotoRig.app$'; then
  echo "The update left files beside the app." >&2
  exit 1
fi
echo "macOS update test passed."
