#!/bin/sh
# Does parsing, resolving and reading a SCIP file work with no network?
# Usage: offline.sh <score-out-dir>, after ./score.sh. Needs the zexp13-ra image.
# Re-scores each fixture, with its index, in a container that has only loopback,
# and compares the output with the one recorded in results/after/.
set -eu
here=$(cd "$(dirname "$0")/.." && pwd) out=$(cd "$1" && pwd)
work=$(ls -d "$out"/work.* | head -1)
(cd "$here" && cargo build -j 6 --release --locked -q)
for dir in "$work"/fixtures/*/; do
  name=$(basename "$dir")
  got=$out/offline-$name.json
  docker run --rm --network none -v "$here/target/release:/bin-under-test:ro" \
    -v "$dir:/fixture:ro" -v "$work/scip/$name:/scip:ro" zexp13-ra \
    /bin-under-test/zx-parser-spike score /fixture/labels.json /fixture/files /scip/index.scip > "$got"
  if cmp -s "$got" "$here/results/after/$name.json"; then same=identical; else same=DIFFERS; fi
  printf '%s\t%s\n' "$name" "$same"
done
