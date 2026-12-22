#!/bin/sh
# Compares scoped Tree-sitter and SCIP call targets for every index made by
# repos-scip.sh. <repos> comes from fetch-repos.sh. Real repositories have no
# labels, so the counts are agreement between two tools, not precision or recall.
set -eu
here=$(cd "$(dirname "$0")" && pwd) repos=$1 scip=$2 out=$(mkdir -p "$3" && cd "$3" && pwd)
(cd "$here" && cargo build -j 6 --release --locked -q)
grep -v '^#' "$here/repos.tsv" | cut -f1 | while read -r id; do
  for dir in "$scip/$id"-rust "$scip/$id"-rust-hardened "$scip/$id"-typescript "$scip/$id"-python; do
    [ -f "$dir/index.scip" ] || continue
    name=$(basename "$dir")
    "$here/target/release/zx-parser-spike" compare "$dir/index.scip" "$repos/$id" > "$out/compare-$name.json"
  done
done
