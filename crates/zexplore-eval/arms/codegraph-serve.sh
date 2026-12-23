#!/bin/sh
# Serves CodeGraph over a private copy of the source and its prebuilt index.
# The workspace is read-only and CodeGraph writes beside the source it reads.
set -eu
copy=$(mktemp -d)
cp -a /workspace/. "$copy"
rm -rf "$copy/.codegraph"
cp -a /opt/tools/codegraph-index "$copy/.codegraph"
export CODEGRAPH_TELEMETRY=0 DO_NOT_TRACK=1 CODEGRAPH_NO_DAEMON=1 CODEGRAPH_NO_UPDATE_CHECK=1
exec /opt/tools/codegraph/bin/codegraph serve --mcp --path "$copy"
