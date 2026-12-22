#!/bin/sh
# usage: run-measure.sh <npm prefix> <clean source checkout> <output file>
# Times CodeGraph on a throwaway copy of the checkout, with no network.
# MODE=atomicity runs atomicity.mjs (rebuild under readers and kill) instead.
set -eu
spike=$(cd "$(dirname "$0")/.." && pwd)
prefix=$(cd "$1" && pwd)
src=$(cd "$2" && pwd)
exec docker run --rm --name "zexp12-codegraph-measure-$$" --network none --cpus 4 --memory 16g \
  -u "$(id -u):$(id -g)" -e HOME=/tmp/h -e CODEGRAPH_TELEMETRY=0 -e DO_NOT_TRACK=1 \
  -v "$prefix:/opt/p:ro" -v "$spike:/spike:ro" -v "$src:/src:ro" \
  node@sha256:57701ab7c5e907b8a28c043c4ae5dad66156fc2016bc05602f07d688cf2c0202 sh -c '
    CG=/opt/p/node_modules/@colbymchenry/codegraph-linux-arm64/bin/codegraph
    [ "$(uname -m)" = x86_64 ] && CG=/opt/p/node_modules/@colbymchenry/codegraph-linux-x64/bin/codegraph
    mkdir -p /tmp/h; cp -a /src /tmp/repo
    CODEGRAPH_NO_DAEMON=1 node --no-warnings /spike/codegraph/"$0".mjs $CG /tmp/repo' "${MODE:-measure}" > "$3"
