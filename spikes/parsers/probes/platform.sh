#!/bin/sh
# Do the pinned producers run natively on this host? Installs them into a scratch
# directory and indexes synthetic projects only. Records, never gates.
# Usage: platform.sh <work-dir>. Prints TSV: host, producer, exit, index bytes,
# documents, definitions, rejected paths, missing files.
set -u
here=$(cd "$(dirname "$0")/.." && pwd) work=$(mkdir -p "$1" && cd "$1" && pwd)
(cd "$here" && cargo build -j 6 --release --locked -q) || exit 1
. "$here/probes/sources.sh"
python=$(command -v python3 || command -v python)

case $(uname -sm) in
  "Linux x86_64") asset=x86_64-unknown-linux-gnu.gz sum=bd94a6cf8f3487179a19b5d3f398670ea21054b0e27c75ca69fae6f2dbd6c84c ;;
  "Linux aarch64") asset=aarch64-unknown-linux-gnu.gz sum=4f541d0f7a0d2960bceb84429d4bf572ae50bc5aca9dc05034cb5529e3ab257d ;;
  "Darwin arm64") asset=aarch64-apple-darwin.gz sum=eb71f5344cb3ab3c91ebd392390388d829c82fe2629a421871cc7247534aad7d ;;
  MINGW*" x86_64"|MSYS*" x86_64") asset=x86_64-pc-windows-msvc.zip sum=7017954a289487bf62a7d72a95f122ad70278a24bbbb8914b30492bb73ab7138 ;;
  *) echo "no pinned rust-analyzer for $(uname -sm)" >&2; exit 1 ;;
esac
mkdir -p "$work/bin" "$work/node"
curl -fsSL -o "$work/$asset" "https://github.com/rust-lang/rust-analyzer/releases/download/2026-12-21/rust-analyzer-$asset"
check() { if command -v sha256sum >/dev/null; then sha256sum -c -; else shasum -a 256 -c -; fi; }
echo "$sum  $work/$asset" | check >&2 || exit 1
case $asset in
  *.gz) gunzip -c "$work/$asset" > "$work/bin/rust-analyzer" && chmod 755 "$work/bin/rust-analyzer" ;;
  # Git Bash has no unzip; the tar that ships with Windows reads zip files.
  *.zip) "$SYSTEMROOT/System32/tar.exe" -xf "$(cygpath -w "$work/$asset")" -C "$(cygpath -w "$work/bin")" ;;
esac
cp "$here/producers/node/package.json" "$here/producers/node/package-lock.json" "$work/node/"
(cd "$work/node" && npm ci --ignore-scripts --no-audit --no-fund >&2) || echo "npm ci failed" >&2
PATH=$work/node/node_modules/.bin:$PATH

echo "node $(node --version); $("$python" --version 2>&1); $("$work/bin/rust-analyzer" --version 2>&1)" >&2
printf 'host\tproducer\texit\tindex_bytes\tdocuments\tdefinitions\trejected_paths\tmissing_files\n'
for lang in rust typescript python; do
  src=$work/$lang
  sources $lang "$src"
  rm -f "$src/index.scip"
  (
    cd "$src" || exit 1
    case $lang in
      rust) "$work/bin/rust-analyzer" scip . --output index.scip ;;
      typescript) scip-typescript index --no-progress-bar --output index.scip ;;
      python) scip-python index --project-name fixture --project-version 0 --output index.scip ;;
    esac
  ) > "$work/$lang.log" 2>&1
  status=$?
  row='- - - - -'
  if [ -f "$src/index.scip" ]; then
    row=$("$here/target/release/zx-parser-spike" scip-info "$src/index.scip" "$src" | "$python" -I -c '
import json, os, sys
i = json.load(sys.stdin)
print(i["index_bytes"], i["documents"], i["definitions"], i["rejected_paths"], i["missing_files"])')
  fi
  [ $status = 0 ] || { echo "--- $lang failed:"; grep -v '^ *at ' "$work/$lang.log" | tail -20; } >&2
  case $row in
    *' 0 0') ;;
    *) [ -f "$src/index.scip" ] && { echo "--- $lang document paths as written:"; grep -a -oE '[A-Za-z0-9_. \\/:-]*[A-Za-z0-9_]\.(ts|py|rs)' "$src/index.scip" | sort -u | head; } >&2 ;;
  esac
  # shellcheck disable=SC2086
  printf '%s\t%s\t%s' "$(uname -sm)" $lang $status; printf '\t%s' $row; printf '\n'
done
