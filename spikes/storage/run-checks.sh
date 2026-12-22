#!/bin/sh
# Correctness checks. Several run at once, so ignore any timing they print.
# Usage: ./run-checks.sh <work directory> [jobs]
bin=$(dirname "$0")/target/release/storage-spike
if [ "$1" = --one ]; then
  work=$2 check=$3 kind=$4; shift 4
  out=$work/out/$check-$kind-${1:-}.txt
  "$bin" "$check" "$work" "$kind" "$@" > "$out" 2>&1 || echo "FAILED: $check $kind $*" >> "$out"
  exit 0
fi
work=$1
mkdir -p "$work/out"
for k in sqlite-full sqlite-normal sqlite-copy redb lmdb flat; do
  echo "kill $k update 120"
  echo "kill $k rebuild 40"
  echo "kill $k first 40"
  echo "kill-with-reader $k"
  echo "contend $k"
  echo "held $k"
  echo "readonly $k"
done | xargs -P "${2:-6}" -L 1 "$0" --one "$work"
"$bin" replace "$work" > "$work/out/replace.txt" 2>&1 || echo "FAILED: replace" >> "$work/out/replace.txt"
cat "$work"/out/*.txt
! grep -q FAILED "$work"/out/*.txt
