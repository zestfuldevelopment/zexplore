#!/bin/sh
# usage: run-shared.sh <npm prefix> <corpus/fixtures directory> <output file>
set -eu
spike=$(cd "$(dirname "$0")/.." && pwd)
prefix=$(cd "$1" && pwd)
fixtures=$(cd "$2" && pwd)
exec docker run --rm --name "zexp12-codegraph-shared-$$" --network none --cpus 4 --memory 16g \
  -u "$(id -u):$(id -g)" -e HOME=/tmp/h -e CODEGRAPH_TELEMETRY=0 -e DO_NOT_TRACK=1 -e CODEGRAPH_NO_DAEMON=1 \
  -v "$prefix:/opt/p:ro" -v "$spike:/spike:ro" -v "$fixtures:/fixtures:ro" \
  node@sha256:57701ab7c5e907b8a28c043c4ae5dad66156fc2016bc05602f07d688cf2c0202 sh -c '
    CG=/opt/p/node_modules/@colbymchenry/codegraph-linux-arm64/bin/codegraph
    [ "$(uname -m)" = x86_64 ] && CG=/opt/p/node_modules/@colbymchenry/codegraph-linux-x64/bin/codegraph
    mkdir -p /tmp/h; exec node --no-warnings /spike/codegraph/score.mjs $CG /fixtures' > "$3"
