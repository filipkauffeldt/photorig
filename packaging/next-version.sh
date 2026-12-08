#!/usr/bin/env bash
# Prints the version of the next release, for example 0.3.0, from the highest vX.Y.Z tag.
# Usage: packaging/next-version.sh <patch|minor|major>
# The first release is 0.1.0 whatever the bump. Tags that are not plain vX.Y.Z, such as
# v1.0.0-rc.1 or test-abc1234, are ignored.
set -euo pipefail

bump="${1:-}"
case "$bump" in
  patch | minor | major) ;;
  *)
    echo "The bump must be patch, minor or major, not \"$bump\"." >&2
    exit 1
    ;;
esac

latest=$(git tag --list 'v*' \
  | grep -E '^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$' \
  | sed 's/^v//' \
  | sort -V \
  | tail -n 1 || true)

if [ -z "$latest" ]; then
  echo 0.1.0
  exit 0
fi

IFS=. read -r major minor patch <<< "$latest"
case "$bump" in
  major) echo "$((major + 1)).0.0" ;;
  minor) echo "$major.$((minor + 1)).0" ;;
  patch) echo "$major.$minor.$((patch + 1))" ;;
esac
