#!/usr/bin/env bash
# Switches an installed PhotoRig Dev to the build the local list has: first with a file changed
# after it was listed, which the app must refuse and still start afterwards, then with the file as
# it was listed. Needs PHOTORIG_TEST_UPDATES.
#
# Usage: dev-switch.sh <installed program> <listed file> <older commit> <newer commit> <work folder>
set -euo pipefail

program="$1"
listed="$2"
older="$3"
newer="$4"
work="$5"
helpers="$(dirname "$0")"

as_the_app_reads_it() {
  if command -v cygpath >/dev/null; then cygpath -w "$1"; else echo "$1"; fi
}

cp "$listed" "$work/listed"
printf 'x' >>"$listed"
PHOTORIG_UPDATE_SELF_TEST="$(as_the_app_reads_it "$work/refused.txt")" "$program" &
for _ in $(seq 120); do
  grep -q '^failed: ' "$work/refused.txt" 2>/dev/null && break
  sleep 1
done
wait || true
cat "$work/refused.txt"
grep -qxF "started main $older" "$work/refused.txt"
grep -q "^failed: the download's signature doesn't match" "$work/refused.txt"

cp "$work/listed" "$listed"
PHOTORIG_UPDATE_SELF_TEST="$(as_the_app_reads_it "$work/switched.txt")" "$program" &
"$helpers/wait-for-report.sh" "$work/switched.txt" "started main $newer" 300
grep -qxF "started main $older" "$work/switched.txt"
"$helpers/wait-for-report.sh" "$work/switched.txt" "up to date" 120
