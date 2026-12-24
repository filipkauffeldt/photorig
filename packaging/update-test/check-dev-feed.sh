#!/usr/bin/env bash
# Checks that a built program carries PhotoRig Dev's key and address, or neither.
#
# Usage: check-dev-feed.sh <program> <present|absent>
set -euo pipefail

program="$1"
expected="$2"

for text in "$(cat packaging/dev-builds/key.pub)" "refs/heads/dev-builds/dev-list.json"; do
  if grep -qaF "$text" "$program"; then
    found=present
  else
    found=absent
  fi
  if [ "$found" != "$expected" ]; then
    echo "\"$text\" is $found in $program, and should be $expected." >&2
    exit 1
  fi
done
