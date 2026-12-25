#!/usr/bin/env bash
# Runs publish.sh against a stand-in for gh, which keeps immutable releases in a folder, and a
# local repository for the list's branch. Only a run on main can use the real ones.
#
# Usage: packaging/dev-builds/test-publish.sh
set -euo pipefail

publish="$(cd "$(dirname "$0")" && pwd)/publish.sh"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export STATE="$work/github" GITHUB_REPOSITORY=owner/photorig GITHUB_SHA=0123456789abcdef
mkdir -p "$STATE/releases" "$work/bin"

cat >"$work/bin/gh" <<'STAND_IN'
#!/usr/bin/env bash
set -euo pipefail
releases="$STATE/releases"
if [ "$1" = api ]; then
  for release in "$releases"/*; do
    jq -n --arg tag "${release##*/}" --argjson draft "$(cat "$release/draft")" \
      --argjson prerelease "$(cat "$release/prerelease")" \
      '{tag_name: $tag, draft: $draft, prerelease: $prerelease}'
  done | jq -s . | jq -r "${*: -1}"
  exit
fi
command="$2" tag="$3"
shift 3
case "$command" in
  create)
    # A tag that a published release has had can never be used again.
    ! grep -qxF "$tag" "$STATE/used-tags" 2>/dev/null
    mkdir "$releases/$tag" "$releases/$tag/assets"
    while [[ "${1:---}" != --* ]]; do
      cp "$1" "$releases/$tag/assets/"
      shift
    done
    [[ " $* " == *" --draft "* && " $* " == *" --latest=false "* ]]
    echo true >"$releases/$tag/draft"
    echo true >"$releases/$tag/prerelease"
    ;;
  edit)
    [[ " $* " == *" --draft=false "* && " $* " == *" --latest=false "* ]]
    echo false >"$releases/$tag/draft"
    echo "$tag" >>"$STATE/used-tags"
    ;;
  delete) rm -r "${releases:?}/$tag" ;;
  download) cp "$releases/$tag/assets/$2" "$4/" ;;
  *) exit 1 ;;
esac
STAND_IN
chmod +x "$work/bin/gh"
export PATH="$work/bin:$PATH"

git init --quiet --bare "$work/origin"
git init --quiet "$work/checkout"
git -C "$work/checkout" remote add origin "$work/origin"
cd "$work/checkout"

a_release() { # <tag> <prerelease> <draft>
  mkdir -p "$STATE/releases/$1/assets"
  echo "$2" >"$STATE/releases/$1/prerelease"
  echo "$3" >"$STATE/releases/$1/draft"
}

# A signed folder whose list names <release> and the files given as name=contents; "name" alone
# is a file of an unchanged build, which the folder does not hold.
a_publication() { # <release> <file>...
  local folder="$work/publication-$1" release="$1" file name contents files='[]'
  shift
  rm -rf "$folder"
  mkdir -p "$folder/files"
  for file in "$@"; do
    name="${file%%=*}" contents="${file#*=}"
    [ "$file" = "$name" ] && contents="$name" || printf '%s' "$contents" >"$folder/files/$name"
    files=$(jq -c --arg name "$name" --argjson size "${#contents}" \
      --arg sha256 "$(printf '%s' "$contents" | sha256sum | cut -d' ' -f1)" \
      '. + [{name: $name, size: $size, sha256: $sha256}]' <<<"$files")
  done
  jq -nc --arg release "$release" --argjson files "$files" \
    '{release: $release, main: {files: $files}, pull_requests: []}' >"$folder/list.json"
  jq -nc --arg list "$(base64 -w0 <"$folder/list.json")" '{list: $list}' >"$folder/dev-list.json"
  echo "$folder"
}

releases() { ls "$STATE/releases" | tr '\n' ' '; }
listed_release() {
  git -C "$work/origin" show dev-builds:dev-list.json | jq -r .list | base64 -d | jq -r .release
}
expect() { # <what> <expected> <actual>
  if [ "$2" != "$3" ]; then
    printf 'FAILED: %s\n  expected: %s\n  actual:   %s\n' "$1" "$2" "$3" >&2
    exit 1
  fi
  echo "ok: $1"
}

others=(v0.1.5 v0.2.0-rc.1 dev-builds dev-builds-x dev-builds-1-2 xdev-builds-3 dev-builds-4.0)
for tag in "${others[@]}"; do a_release "$tag" true false; done
a_release dev-builds-7 false false
a_release dev-builds-99 true true

"$publish" "$(a_publication dev-builds-101 main.exe=one main.rpm=two)"
expect "the first publish writes the list" dev-builds-101 "$(listed_release)"
expect "it publishes a pre-release with every file" "false true main.exe main.rpm " \
  "$(cat "$STATE/releases/dev-builds-101/draft") $(cat "$STATE/releases/dev-builds-101/prerelease") $(ls "$STATE/releases/dev-builds-101/assets" | tr '\n' ' ')"
expect "a leftover draft is removed" "" "$(releases | grep -ow dev-builds-99 || true)"

"$publish" "$(a_publication dev-builds-201 main.exe main.rpm=three)" 2>/dev/null &&
  expect "an unchanged file that differs from the list is refused" refused published
expect "and leaves the list as it was" dev-builds-101 "$(listed_release)"

printf 'main.exe' >"$STATE/releases/dev-builds-101/assets/main.exe"
"$publish" "$(a_publication dev-builds-201 main.exe main.rpm=three)"
expect "an unchanged file comes from the previous release" main.exe \
  "$(cat "$STATE/releases/dev-builds-201/assets/main.exe")"
"$publish" "$(a_publication dev-builds-201 main.exe main.rpm=three)"
expect "a second attempt of the job finds its release published" dev-builds-201 "$(listed_release)"

"$publish" "$(a_publication dev-builds-301 main.exe)"
expect "the branch holds one commit with the list" "1 dev-list.json" \
  "$(git -C "$work/origin" rev-list --count dev-builds) $(git -C "$work/origin" ls-tree --name-only dev-builds)"
expect "only the newest two Dev releases stay, and nothing else is touched" \
  "$(printf '%s\n' "${others[@]}" dev-builds-7 dev-builds-201 dev-builds-301 | sort | tr '\n' ' ')" \
  "$(ls "$STATE/releases" | sort | tr '\n' ' ')"

"$publish" "$(a_publication dev-builds-102 main.exe)" 2>/dev/null &&
  expect "an older run may not replace a newer one" refused published
expect "the list stays the newest" dev-builds-301 "$(listed_release)"
