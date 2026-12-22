#!/bin/sh
# usage: run-probe.sh <npm prefix holding @colbymchenry/codegraph> <empty output dir>
# Runs every CodeGraph probe in a container with no network and no access to your HOME.
set -eu
spike=$(cd "$(dirname "$0")/.." && pwd)
prefix=$(cd "$1" && pwd)
mkdir -p "$2"; out=$(cd "$2" && pwd)
exec docker run --rm --name "zexp12-codegraph-$$" --network none --cpus 4 --memory 16g \
  -u "$(id -u):$(id -g)" -e HOME=/tmp/h -e CODEGRAPH_TELEMETRY=0 -e DO_NOT_TRACK=1 \
  -v "$prefix:/opt/p:ro" -v "$spike:/spike:ro" -v "$out:/out" \
  node@sha256:57701ab7c5e907b8a28c043c4ae5dad66156fc2016bc05602f07d688cf2c0202 sh /spike/codegraph/probe-inner.sh
