#!/usr/bin/env bash
# Builds the dmg into target/release with cargo-packager. hdiutil on the macOS runners now and
# then fails to create the image with "Resource busy", so a failed attempt is tried again after a
# short pause. The app is already built by then, so another attempt only packages it again.
set -euo pipefail

attempts=3
pause_seconds=15

for attempt in $(seq "$attempts"); do
  if cargo packager -p photorig-app --release --formats dmg; then
    exit 0
  fi
  if [ "$attempt" -lt "$attempts" ]; then
    echo "::warning::Building the dmg failed on attempt $attempt of $attempts; trying again in $pause_seconds seconds."
    sleep "$pause_seconds"
  fi
done
echo "::error::Building the dmg failed on all $attempts attempts; the output of each is above."
exit 1
