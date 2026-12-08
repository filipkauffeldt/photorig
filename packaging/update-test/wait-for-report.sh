#!/usr/bin/env bash
# Waits until the update self-test report has a line, and fails with the report if it never comes
# or the report says the self-test failed.
#
# Usage: wait-for-report.sh <report file> <line> [seconds]
set -euo pipefail

report="$1"
line="$2"
seconds="${3:-300}"

for _ in $(seq "$seconds"); do
  if [ -f "$report" ] && grep -q '^failed: ' "$report"; then
    echo "The update self-test failed:" >&2
    cat "$report" >&2
    exit 1
  fi
  if [ -f "$report" ] && grep -qxF "$line" "$report"; then
    echo "The report has \"$line\":"
    cat "$report"
    exit 0
  fi
  sleep 1
done

echo "The report never had \"$line\" within $seconds seconds. It has:" >&2
cat "$report" >&2 2>/dev/null || echo "(no report)" >&2
exit 1
