#!/bin/sh
# Times the SQLite store on the nine pinned repositories (ZEXP-55), one at a time, and prints the
# table. Fetches public source into <work dir>, which must be outside this repository. Runs none
# of it. Usage: ./run-real-repos.sh <work dir> [results.tsv]
set -eu
here=$(cd "$(dirname "$0")" && pwd)
parsers=$here/../parsers
work=$(mkdir -p "$1" && cd "$1" && pwd)
out=${2:-$work/real-repos.tsv}
(cd "$here" && cargo build -q --release --locked -j 4)
(cd "$parsers" && cargo build -q --release --locked -j 4)
sh "$parsers/fetch-repos.sh" "$work/repos" >&2
echo "# $(date -u +%FT%TZ) $(uname -sm), $(nproc) CPUs, $(git --version)" > "$out"
grep -v '^#' "$parsers/repos.tsv" | cut -f1 | while read -r id; do
  "$parsers/target/release/zx-parser-spike" rows "$work/repos/$id" > "$work/$id.rows"
  "$here/target/release/storage-spike" real "$work" "$id" "$work/repos/$id" "$work/$id.rows" >> "$out"
done
python3 "$here/results/real-repos-table.py" "$out"
