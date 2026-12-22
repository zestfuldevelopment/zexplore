#!/usr/bin/env bash
# Runs the fixture reader where the caller has taken the network away, and times
# it (EXP-PLAT-001). Fails if the output differs from the run with a network.
#
#   offline-reader.sh READER OUT RUNS
set -euo pipefail
reader=$1
out=$(cd "$2" && pwd)
runs=$3
now() { perl -MTime::HiRes=time -e 'printf "%.6f", time'; }

cd corpus/fixtures
times=()
for _ in $(seq "$runs"); do
  start=$(now)
  "$reader" verify */manifest.json > "$out/offline-report.json"
  end=$(now)
  times+=("$(awk -v a="$start" -v b="$end" 'BEGIN { printf "%.1f", (b - a) * 1000 }')")
done
jq -S 'map(del(.host))' "$out/offline-report.json" | tr -d '\r' | diff "$out/compare/reader.json" -
printf '%s\n' "${times[@]}" | jq -s . > "$out/offline-times.json"
