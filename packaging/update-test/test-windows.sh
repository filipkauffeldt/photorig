#!/usr/bin/env bash
# Installs the older version for the current user, starts it against the local feed, and checks
# that it runs the newer installer, which upgrades the install and starts the new version.
#
# Usage: test-windows.sh <feed folder> <older installer> <older version> <newer version> <public key file>
set -euo pipefail

feed="$1"
older_installer="$2"
older="$3"
newer="$4"
public_key="$5"
helpers="$(dirname "$0")"
source "$helpers/feed-server.sh"
start_feed_server "$feed" "$older" "$public_key"

installed="$LOCALAPPDATA/PhotoRig/photorig.exe"
uninstall_key='HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\PhotoRig'
installed_version() {
  reg query "$uninstall_key" //v DisplayVersion | grep -o '[0-9][0-9.]*[^ ]*$' | tr -d '\r'
}

MSYS_NO_PATHCONV=1 "$older_installer" /S
test "$(installed_version)" = "$older"

work=$(mktemp -d)
report="$work/report.txt"
PHOTORIG_UPDATE_SELF_TEST="$(cygpath -w "$report")" "$installed" &
"$helpers/wait-for-report.sh" "$report" "installer started" 120
"$helpers/wait-for-report.sh" "$report" "started $newer" 300
"$helpers/wait-for-report.sh" "$report" "up to date" 60
test "$(installed_version)" = "$newer"
grep -qaF "$newer" "$installed"
echo "Windows update test passed."
