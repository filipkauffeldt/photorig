#!/usr/bin/env bash
# Starts a packaged app on 50 made-up photos and checks that it is still running after a while
# and wrote no crash log. With SCREENSHOT set it also saves the X screen there and checks that
# the window drew a picture, not a blank or a single color.
#
# Usage: smoke-test.sh <command that starts the app> [its arguments]
#
# A release build cannot snapshot itself with --snap: Rune reads its headless flags only in
# builds with its tooling feature, and the packages leave that out.
set -euo pipefail

seconds_to_run=20
fewest_colors_of_a_drawn_window=64

work=$(mktemp -d)
config="$work/config"

"$@" --synthetic 50 --config "$config" >"$work/output.txt" 2>&1 &
app=$!
sleep "$seconds_to_run"

if ! kill -0 "$app" 2>/dev/null; then
  echo "The app quit within $seconds_to_run seconds. Its output:" >&2
  cat "$work/output.txt" >&2
  exit 1
fi

if [ -n "${SCREENSHOT:-}" ]; then
  import -window root "$SCREENSHOT"
  colors=$(identify -format '%k' "$SCREENSHOT")
  echo "The screen shows $colors colors."
  if [ "$colors" -lt "$fewest_colors_of_a_drawn_window" ]; then
    echo "The app's window shows nothing." >&2
    exit 1
  fi
fi

kill "$app"
wait "$app" || true

if [ -n "$(ls -A "$config/crashes" 2>/dev/null)" ]; then
  echo "The app wrote a crash log:" >&2
  cat "$config"/crashes/* >&2
  exit 1
fi
echo "The app ran for $seconds_to_run seconds without a crash."
