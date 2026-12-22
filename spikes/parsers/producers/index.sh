#!/bin/sh
# Index a copy of a source tree with a pinned producer, offline, in a container.
# Usage: index.sh <rust|rust-hardened|typescript|python> <source-dir> <out-dir>
# `rust` and `python` can run code from the tree. Use synthetic or trusted input.
# Writes <out-dir>/index.scip, producer.log and cost.txt (seconds, peak KiB).
set -eu
lang=$1 src=$(cd "$2" && pwd) out=$(mkdir -p "$3" && cd "$3" && pwd)
case $lang in
  rust) image=zexp13-ra cmd='rust-analyzer scip . --output /out/index.scip' ;;
  rust-hardened)
    image=zexp13-ra
    cmd='printf "{\"cargo\":{\"buildScripts\":{\"enable\":false,\"overrideCommand\":[\"true\"]}},\"procMacro\":{\"enable\":false}}" > /tmp/ra.json
      export RUSTUP_TOOLCHAIN=$(cd / && rustup show active-toolchain | cut -d" " -f1)
      export RUSTC=$(cd / && rustup which rustc) RUSTC_WRAPPER= RUSTC_WORKSPACE_WRAPPER= CARGO_NET_OFFLINE=true
      rust-analyzer scip . --config-path /tmp/ra.json --output /out/index.scip' ;;
  typescript) image=zexp13-node cmd='scip-typescript index --no-progress-bar --output /out/index.scip' ;;
  python) image=zexp13-node cmd='scip-python index --project-name fixture --project-version 0 --output /out/index.scip' ;;
  *) echo "unknown language $lang" >&2; exit 2 ;;
esac
docker run --rm --network none --user "$(id -u):$(id -g)" --memory 8g --cpus 6 --pids-limit 1024 \
  -e HOME=/tmp/home -e CARGO_HOME=/tmp/cargo -v "$src:/src:ro" -v "$out:/out" "$image" sh -c \
  "mkdir -p /tmp/home /tmp/work && cp -R /src/. /tmp/work && cd /tmp/work && cat > /tmp/run.sh <<'RUN'
$cmd
RUN
command time -o /out/cost.txt -f '%e %M' timeout 1800 sh -e /tmp/run.sh > /out/producer.log 2>&1"
