#!/usr/bin/env bash
# Publishes a signed folder as one "PhotoRig Dev" release. The repository's releases are immutable,
# so each publish makes its own: a draft with every file the list names, then a pre-release, never
# "latest", so neither the website's download links nor the released app's updater see it. Only
# then is the list written, to the branch dev-builds, which PhotoRig Dev reads. The newest two Dev
# releases stay, for a download under way or a list still cached; older ones are removed.
#
# Usage: packaging/dev-builds/publish.sh <folder>
set -euo pipefail
shopt -s inherit_errexit

folder="$1"
branch=dev-builds
tag=$(jq -r .release "$folder/list.json")
listed='[.main, .pull_requests[].build][] | select(. != null) | .files[]'

# The tags, among Dev releases' and no others, of the releases that a jq condition selects.
dev_releases_that() {
  gh api --paginate "repos/$GITHUB_REPOSITORY/releases" --jq ".[] | select($1) | .tag_name" |
    { grep -Ex 'dev-builds-[0-9]+' || true; }
}

# The release that the list on the branch names; nothing before the first publish.
release_on_the_branch() {
  local found=0
  git ls-remote --exit-code origin "refs/heads/$branch" >/dev/null || found=$?
  case $found in
    0)
      git fetch --quiet origin "refs/heads/$branch"
      git show FETCH_HEAD:dev-list.json | jq -r .list | base64 -d | jq -r .release
      ;;
    2) ;;
    *) return "$found" ;;
  esac
}

# A listed file that this run did not sign is in the previous release.
gather_the_listed_files() {
  local previous="$1" name size sha256
  mkdir -p "$folder/files"
  jq -r "$listed | \"\(.name) \(.size) \(.sha256)\"" "$folder/list.json" |
    while read -r name size sha256; do
      if [ ! -f "$folder/files/$name" ]; then
        gh release download "$previous" --pattern "$name" --dir "$folder/files" </dev/null
      fi
      if [ "$(stat -c %s "$folder/files/$name")" != "$size" ] ||
        [ "$(sha256sum <"$folder/files/$name" | cut -d' ' -f1)" != "$sha256" ]; then
        echo "::error::$name is not the file the list names." >&2
        exit 1
      fi
    done
}

publish_the_release() {
  local draft published names files
  dev_releases_that '.draft and .prerelease' | while read -r draft; do
    gh release delete "$draft" --yes </dev/null
  done
  # An earlier attempt of this job may have got as far as publishing it.
  published=$(dev_releases_that '.draft | not')
  if grep -qxF "$tag" <<<"$published"; then
    return
  fi
  names=$(jq -r "$listed | .name" "$folder/list.json")
  files=()
  for name in $names; do
    files+=("$folder/files/$name")
  done
  gh release create "$tag" "${files[@]}" --draft --prerelease --latest=false \
    --target "$GITHUB_SHA" --title "PhotoRig Dev" \
    --notes "Builds of main and of open pull requests, for PhotoRig Dev to update itself from. They are not releases; download PhotoRig from the latest release."
  gh release edit "$tag" --draft=false --prerelease --latest=false
}

# The branch holds one commit with one file, so that it gathers no history.
write_the_list() {
  local blob tree commit
  blob=$(git hash-object -w "$folder/dev-list.json")
  tree=$(printf '100644 blob %s\tdev-list.json\n' "$blob" | git mktree)
  commit=$(git -c user.name='github-actions[bot]' \
    -c user.email='41898282+github-actions[bot]@users.noreply.github.com' \
    commit-tree "$tree" -m "The list of $tag")
  git push --quiet --force origin "$commit:refs/heads/$branch"
}

remove_older_releases() {
  local old
  dev_releases_that '.prerelease and (.draft | not)' | sort -t- -k3,3n | head -n -2 |
    while read -r old; do
      gh release delete "$old" --yes --cleanup-tag </dev/null
    done
}

previous=$(release_on_the_branch)
if [ -n "$previous" ] && [ "${previous##*-}" -gt "${tag##*-}" ]; then
  echo "::error::A newer run has already published $previous." >&2
  exit 1
fi
gather_the_listed_files "$previous"
publish_the_release
write_the_list
remove_older_releases
