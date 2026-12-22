#!/bin/sh
# Fails if a checkout rewrote any tracked file. Usage: unchanged.sh <checkout>
set -eu
cd "$1"
tmp=$(mktemp -d)
git ls-files -s | awk -F'\t' '{split($1, a, " "); print a[2] "\t" $2}' > "$tmp/index"
git ls-files | git hash-object --no-filters --stdin-paths | tr -d '\r' > "$tmp/disk"
git ls-files | paste "$tmp/disk" - > "$tmp/now"
diff "$tmp/index" "$tmp/now"
echo "$(wc -l < "$tmp/disk" | tr -d ' ') tracked files match the index byte for byte"
