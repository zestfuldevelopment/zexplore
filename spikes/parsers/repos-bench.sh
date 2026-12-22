#!/bin/sh
# Benchmarks parsing and resolution on every repository of repos.tsv: 5 repetitions,
# 6 threads. <repos> comes from fetch-repos.sh. Writes <out>/bench-<id>.json.
set -eu
here=$(cd "$(dirname "$0")" && pwd) repos=$1 out=$(mkdir -p "$2" && cd "$2" && pwd)
(cd "$here" && cargo build -j 6 --release --locked -q)
grep -v '^#' "$here/repos.tsv" | cut -f1 | while read -r id; do
  "$here/target/release/zx-parser-spike" bench "$repos/$id" 5 6 > "$out/bench-$id.json"
done
