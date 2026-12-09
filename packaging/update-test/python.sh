#!/usr/bin/env bash
# Runs Python 3 under whichever name this runner has it: python3 on macOS and Linux, python on
# Windows, where python3 can be the Microsoft Store's placeholder.
set -euo pipefail

if python3 --version >/dev/null 2>&1; then
  exec python3 "$@"
fi
exec python "$@"
