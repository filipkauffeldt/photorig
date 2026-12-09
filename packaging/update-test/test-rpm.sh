#!/usr/bin/env bash
# Installs the older rpm in a Fedora container and starts it against the local feed, which this
# script serves on the host. The container has no one to answer pkexec, so the test runs the app
# as root and PHOTORIG_UPDATE_SELF_TEST_AS_ROOT makes it call dnf directly; every other step is
# the real one.
#
# Usage: test-rpm.sh <feed folder> <older rpm> <older version> <newer version> <public key file>
set -euo pipefail

feed="$1"
older_rpm="$2"
older="$3"
newer="$4"
public_key="$5"
helpers="$(cd "$(dirname "$0")" && pwd)"
source "$helpers/feed-server.sh"
start_feed_server "$feed" "$older" "$public_key"

rpm_folder="$(cd "$(dirname "$older_rpm")" && pwd)"
docker run --rm --network host \
  -v "$helpers:/helpers:ro" -v "$rpm_folder:/packages:ro" \
  -e PHOTORIG_TEST_UPDATES -e OLDER_RPM="$(basename "$older_rpm")" -e NEWER="$newer" \
  fedora:latest bash -euo pipefail -c '
    dnf install -y --setopt=install_weak_deps=False "/packages/$OLDER_RPM" >/dev/null
    rpm -q photorig
    PHOTORIG_UPDATE_SELF_TEST=/tmp/report.txt PHOTORIG_UPDATE_SELF_TEST_AS_ROOT=1 photorig
    /helpers/wait-for-report.sh /tmp/report.txt "relaunching /usr/bin/photorig" 120
    /helpers/wait-for-report.sh /tmp/report.txt "started $NEWER" 60
    /helpers/wait-for-report.sh /tmp/report.txt "up to date" 60
    test "$(rpm -q --qf "%{VERSION}" photorig)" = "$(echo "$NEWER" | tr - "~")"'
echo "rpm update test passed."
