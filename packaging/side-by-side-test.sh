#!/usr/bin/env bash
# On Windows: installs the released PhotoRig and PhotoRig Dev beside it, runs Dev without --config,
# and uninstalls Dev again, and checks that the released app, its data and its uninstall entry are
# never touched. Only for a throwaway account: it installs and runs both apps with their real folders.
#
# Usage: side-by-side-test.sh <released installer> <Dev installer>
set -euo pipefail

released_installer="$1"
dev_installer="$2"
seconds_to_run=20

release_folder="$LOCALAPPDATA/PhotoRig"
release_data="$APPDATA/photorig"
release_entry='HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\PhotoRig'
dev_folder="$LOCALAPPDATA/PhotoRig Dev"
dev_data="$APPDATA/photorig-dev"
dev_entry='HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\PhotoRig Dev'
work=$(mktemp -d)

fail() {
  echo "::error::$1" >&2
  exit 1
}

install() {
  MSYS_NO_PATHCONV=1 "$1" /S
}

has_entry() {
  reg query "$1" >/dev/null 2>&1
}

start() {
  "$1" >"$work/output.txt" 2>&1 &
  app=$!
  sleep "$seconds_to_run"
  kill -0 "$app" 2>/dev/null || fail "$1 quit on its own: $(cat "$work/output.txt")"
}

stop() {
  kill "$1"
  wait "$1" || true
}

fingerprint() {
  (cd "$1" && find . -type f -exec sha256sum {} + | sort -k 2)
}

photorig_folders() {
  ls "$APPDATA" "$LOCALAPPDATA" | grep -i '^photorig' | sort
}

uninstall_dev() {
  # The uninstaller hands over to a copy of itself and returns, so this waits for what it removes.
  MSYS_NO_PATHCONV=1 "$dev_folder/uninstall.exe" /S
  for _ in $(seq 60); do
    if [ ! -e "$dev_folder/photorig-dev.exe" ] && ! has_entry "$dev_entry"; then
      return 0
    fi
    sleep 1
  done
  fail "PhotoRig Dev did not uninstall."
}

[ ! -e "$release_data" ] && [ ! -e "$dev_data" ] || fail "This account has PhotoRig data already."
install "$released_installer"
mkdir -p "$release_data"
printf '[updates]\ncheck_at_startup = false\n' >"$release_data/settings.toml"
start "$release_folder/photorig.exe"
stop "$app"
fingerprint "$release_folder" >"$work/release-folder"
fingerprint "$release_data" >"$work/release-data"
photorig_folders >"$work/folders"

release_is_untouched() {
  diff "$work/release-folder" <(fingerprint "$release_folder") || fail "The released app's install folder changed."
  diff "$work/release-data" <(fingerprint "$release_data") || fail "The released app's data changed."
  has_entry "$release_entry" || fail "The released app's uninstall entry is gone."
}

install "$dev_installer"
[ -f "$dev_folder/photorig-dev.exe" ] || fail "PhotoRig Dev is not installed in its own folder."
[ -f "$release_folder/photorig.exe" ] || fail "The released executable is gone."
has_entry "$dev_entry" || fail "PhotoRig Dev has no uninstall entry of its own."
release_is_untouched

start "$dev_folder/photorig-dev.exe"
stop "$app"
[ -f "$dev_data/state.sqlite" ] || fail "PhotoRig Dev wrote no data in its own folder."
new_folders=$(comm -13 "$work/folders" <(photorig_folders))
echo "New folders: $new_folders"
if echo "$new_folders" | grep -vixE '(photorig dev|photorig-dev)?'; then
  fail "PhotoRig Dev wrote outside its own folders."
fi
release_is_untouched

# With the released app open, neither installing Dev over itself nor uninstalling it closes it.
start "$release_folder/photorig.exe"
released_app=$app
install "$dev_installer"
kill -0 "$released_app" 2>/dev/null || fail "Installing PhotoRig Dev closed the released app."
uninstall_dev
kill -0 "$released_app" 2>/dev/null || fail "Uninstalling PhotoRig Dev closed the released app."
stop "$released_app"

[ -f "$release_folder/photorig.exe" ] || fail "Uninstalling PhotoRig Dev removed the released executable."
has_entry "$release_entry" || fail "Uninstalling PhotoRig Dev removed the released app's uninstall entry."
[ -f "$release_data/settings.toml" ] || fail "Uninstalling PhotoRig Dev removed the released app's data."
[ -f "$dev_data/state.sqlite" ] || fail "Uninstalling PhotoRig Dev removed its data."
echo "PhotoRig Dev lives beside the released app."
