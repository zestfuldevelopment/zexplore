#!/bin/sh
# Timings, strictly one at a time.
# Usage: ./run-timings.sh <work directory> <S|M|L> [store or all]
bin=$(dirname "$0")/target/release/storage-spike
mkdir -p "$1"
echo "# $(date -u +%FT%TZ) load before:$(uptime | sed 's/.*average://')" >&2
"$bin" bench "$1" "${3:-all}" "$2"
echo "# load after:$(uptime | sed 's/.*average://')" >&2
