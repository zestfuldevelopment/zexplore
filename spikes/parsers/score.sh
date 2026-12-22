#!/bin/sh
# Scores Tree-sitter and SCIP against the ZEXP-9 fixtures at one commit.
# Usage: score.sh <fixtures-commit> <out-dir>
# Needs the images from producers/ and the commit fetched. `blind` applies
# blind-resolver.patch, giving the resolver as it was before the fixtures were read.
set -eu
here=$(cd "$(dirname "$0")" && pwd) ref=$1 out=$(mkdir -p "$2" && cd "$2" && pwd)
work=$(mktemp -d "$out/work.XXXXXX")
mkdir "$work/fixtures" "$work/blind" "$work/scip"
top=$(git -C "$here" rev-parse --show-toplevel)
git -C "$top" archive "$ref:corpus/fixtures" | tar -x -C "$work/fixtures"
cp -R "$here/Cargo.toml" "$here/Cargo.lock" "$here/extract" "$work/blind/"
patch -s -d "$work/blind" -p1 < "$here/blind-resolver.patch"
(cd "$here" && cargo build -j 6 --release --locked -q)
(cd "$work/blind" && CARGO_TARGET_DIR="$work/blind-target" cargo build -j 6 --release --locked -q)
mkdir -p "$out/blind" "$out/after"
for dir in "$work"/fixtures/*/; do
  name=$(basename "$dir")
  case $name in rust-*) lang=rust ;; typescript-*) lang=typescript ;; *) lang=python ;; esac
  "$here/producers/index.sh" $lang "$dir/files" "$work/scip/$name"
  "$work/blind-target/release/zx-parser-spike" score "$dir/labels.json" "$dir/files" "$work/scip/$name/index.scip" > "$out/blind/$name.json"
  "$here/target/release/zx-parser-spike" score "$dir/labels.json" "$dir/files" "$work/scip/$name/index.scip" > "$out/after/$name.json"
  printf '%s\t%s\t%s\t%s\n' "$name" "$lang" "$(cut -d' ' -f1 "$work/scip/$name/cost.txt")" "$(wc -c < "$work/scip/$name/index.scip" | tr -d ' ')"
done > "$out/fixture-cost.tsv"
python3 -I "$here/summarize.py" "$out"/blind/*.json > "$out/blind.md"
python3 -I "$here/summarize.py" "$out"/after/*.json > "$out/after.md"
echo "$ref" > "$out/fixtures-commit.txt"
