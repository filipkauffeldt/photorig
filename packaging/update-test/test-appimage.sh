#!/usr/bin/env bash
# Starts the older AppImage against the local feed and checks that it replaces its own file with
# the newer AppImage and starts it.
#
# Usage: test-appimage.sh <feed folder> <older AppImage> <older version> <newer version> <public key file>
set -euo pipefail

feed="$1"
older_appimage="$2"
older="$3"
newer="$4"
public_key="$5"
helpers="$(dirname "$0")"
source "$helpers/feed-server.sh"
start_feed_server "$feed" "$older" "$public_key"

work=$(mktemp -d)
appimage="$work/Apps/PhotoRig.AppImage"
mkdir "$work/Apps"
cp "$older_appimage" "$appimage"
chmod 755 "$appimage"

PHOTORIG_UPDATE_SELF_TEST="$work/report.txt" "$appimage"
"$helpers/wait-for-report.sh" "$work/report.txt" "relaunching $appimage" 60
"$helpers/wait-for-report.sh" "$work/report.txt" "started $newer" 120
"$helpers/wait-for-report.sh" "$work/report.txt" "up to date" 60
cmp "$appimage" "$feed/photorig-$newer-linux-x86_64.AppImage"
test "$(stat -c %a "$appimage")" = 755
if ls -A "$work/Apps" | grep -v '^PhotoRig.AppImage$'; then
  echo "The update left files beside the AppImage." >&2
  exit 1
fi
echo "AppImage update test passed."
