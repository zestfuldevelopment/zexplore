#!/bin/sh
# Index a pinned third-party repository in containers only.
# Usage: index-repo.sh <rust|rust-hardened|typescript|python> <source-dir> <work-dir>
# Step 1 (network on) fetches dependencies with install scripts disabled. It is
# not guaranteed to run no repository code. Step 2 (network off) indexes.
# Writes <work-dir>/index.scip, fetch.log, producer.log, cost.txt (s, peak KiB).
set -eu
lang=$1 src=$(cd "$2" && pwd) work=$(mkdir -p "$3" && cd "$3" && pwd)
mkdir -p "$work/tree" "$work/cache"
cp -R "$src/." "$work/tree/"
fetch=: flags=
case $lang in
  rust|rust-hardened)
    image=zexp13-ra
    fetch='cargo fetch -q'
    index='rust-analyzer scip . --output /out/index.scip'
    [ "$lang" = rust-hardened ] && index='printf "{\"cargo\":{\"buildScripts\":{\"enable\":false,\"overrideCommand\":[\"true\"]}},\"procMacro\":{\"enable\":false}}" > /tmp/ra.json
      export RUSTUP_TOOLCHAIN=$(cd / && rustup show active-toolchain | cut -d" " -f1)
      export RUSTC=$(cd / && rustup which rustc) RUSTC_WRAPPER= RUSTC_WORKSPACE_WRAPPER=
      rust-analyzer scip . --config-path /tmp/ra.json --output /out/index.scip' ;;
  typescript)
    image=zexp13-node
    fetch='if [ -f pnpm-lock.yaml ]; then pnpm install --ignore-scripts --frozen-lockfile; elif [ -f package-lock.json ]; then npm ci --ignore-scripts --no-audit --no-fund; else npm install --ignore-scripts --no-audit --no-fund; fi'
    index='scip-typescript index --no-progress-bar --output /out/index.scip' ;;
  python)
    image=zexp13-node
    index='scip-python index --project-name fixture --project-version 0 --quiet --output /out/index.scip' ;;
  *) echo "unknown language $lang" >&2; exit 2 ;;
esac
run() { # <network> <script>
  docker run --rm --network "$1" --user "$(id -u):$(id -g)" --memory 16g --cpus 6 --pids-limit 2048 \
    -e HOME=/out/cache -e CARGO_HOME=/out/cache/cargo -e npm_config_manage_package_manager_versions=false \
    -e NODE_OPTIONS=--max-old-space-size=8192 -v "$work:/out" -w /out/tree "$image" sh -c "$2"
}
run bridge "$fetch" > "$work/fetch.log" 2>&1 || echo "fetch failed; indexing without dependencies" >> "$work/fetch.log"
printf '%s\n' "$index" > "$work/index-cmd.sh"
run none 'CARGO_NET_OFFLINE=true command time -o /out/cost.txt -f "%e %M" timeout 1800 sh -e /out/index-cmd.sh > /out/producer.log 2>&1'
