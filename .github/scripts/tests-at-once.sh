#!/usr/bin/env bash
# Runs the test programs of the root workspace several at a time, then the doc tests
# (ZEXP-185, EXP-PLAT-001). `cargo test` runs them one after another, which on Windows
# came close to the time limit of the job.
#
# Cargo builds the programs and names them, so none can be left out here. Each one runs
# in the folder of its package, as under cargo, and its output is printed in one piece.
# The sandbox tests are not built, as with `--no-default-features` elsewhere.
#
# Needs bash 4.3 or later, for `wait -n`.
#
#   tests-at-once.sh NUMBER [argument for each test program...]
set -euo pipefail
at_once=$1
shift
tests=(cargo test --workspace --locked --no-default-features)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

"${tests[@]}" --no-run --message-format=json-render-diagnostics > "$work/built.json"
# program, folder of its package, source file, the word cargo puts before the file
jq -r 'select(.reason == "compiler-artifact" and .profile.test and .executable != null)
    | [.executable, .manifest_path, .target.src_path,
       (if .target.kind == ["test"] then "" else "unittests " end)] | join("\t")' \
  "$work/built.json" | tr -d '\r' | tr '\\' '/' > "$work/listed"

# Cargo's description of the workspace says which test programs there are. Each has to be
# among those just built, so that a change to the filter above cannot drop one unseen.
cargo metadata --locked --no-deps --format-version 1 |
  jq -r '.packages[].targets[]
    | select(.test and (."required-features" // [] | length == 0)) | .src_path' |
  tr -d '\r' | tr '\\' '/' | sort > "$work/expected"
if ! cut -f3 "$work/listed" | sort | diff "$work/expected" -; then
  echo "error: the test programs built are not those of the workspace (< expected, > built)"
  exit 1
fi

awk -F '\t' -v OFS='\t' '{ sub(/\/Cargo\.toml$/, "", $2); sub("^" $2 "/", "", $3); print }' \
  "$work/listed" > "$work/programs"
count=$(wc -l < "$work/programs")
test "$count" -gt 0

n=0
while IFS=$'\t' read -r program folder source word; do
  n=$((n + 1))
  while (($(jobs -rp | wc -l) >= at_once)); do wait -n || true; done
  (
    cd "$folder"
    status=0
    CARGO_MANIFEST_DIR=$folder "$program" "$@" < /dev/null > "$work/$n.log" 2>&1 || status=$?
    echo "$status" > "$work/$n.status"
    echo "ended with status $status: $folder/$source"
  ) &
done < "$work/programs"
wait

failed=0
n=0
while IFS=$'\t' read -r program folder source word; do
  n=$((n + 1))
  echo "     Running $word$source ($program)"
  cat "$work/$n.log"
  status=$(cat "$work/$n.status" 2>/dev/null || echo none)
  if [ "$status" != 0 ]; then
    echo "error: status $status from $folder/$source"
    failed=1
  fi
done < "$work/programs"

"${tests[@]}" --doc -- "$@" || failed=1
echo "$count test programs, $at_once at a time"
exit "$failed"
