#!/bin/sh
# Fetches the pinned public repositories of repos.tsv into <dir>. Third-party
# source: keep <dir> outside this repository. Nothing in it is run here.
set -eu
here=$(cd "$(dirname "$0")" && pwd) dir=$(mkdir -p "$1" && cd "$1" && pwd)
grep -v '^#' "$here/repos.tsv" | while IFS="$(printf '\t')" read -r id _size url commit; do
  [ -d "$dir/$id/.git" ] || git init -q "$dir/$id"
  if [ "$(git -C "$dir/$id" rev-parse -q --verify HEAD)" = "$commit" ]; then
    echo "$id $commit"
    continue
  fi
  git -C "$dir/$id" -c core.hooksPath=/dev/null fetch -q --depth 1 "$url" "$commit"
  git -C "$dir/$id" -c core.hooksPath=/dev/null -c advice.detachedHead=false checkout -q "$commit"
  echo "$id $(git -C "$dir/$id" rev-parse HEAD)"
done
