#!/bin/sh
# Runs inside the container started by run-probe.sh. Never run this on the host.
CG=/opt/p/node_modules/@colbymchenry/codegraph-linux-arm64/bin/codegraph
[ "$(uname -m)" = x86_64 ] && CG=/opt/p/node_modules/@colbymchenry/codegraph-linux-x64/bin/codegraph
S=/spike
mkdir -p /tmp/h
fresh() { rm -rf "$1"; mkdir -p "$1"; cp -a $S/fixture/. "$1"/; }
dump() { node --no-warnings $S/codegraph/dump.mjs "$1/.codegraph/codegraph.db"; }
q() { echo "\$ codegraph $*"; $CG "$@" 2>&1; echo "[exit $?]"; }

fresh /tmp/a; cd /tmp/a
$CG init . >/dev/null 2>&1
$CG status --json . | sed -E 's/"lastIndexed":"[^"]*"/"lastIndexed":"<time>"/' > /out/status.json
$CG files -p . > /out/files.txt
dump /tmp/a > /out/dump.txt
for s in parse_config dispatch parseConfig JsonParser::parseConfig LineParser::parseConfig run reflect missing_symbol_zz; do
  q callers "$s" -j -p . > "/out/callers-$(echo "$s" | tr ':' '_').txt"
done
q callers parse_config --limit 1 -j -p . > /out/callers-limit1.txt
q callers parse_config -f rs/src/config.rs -j -p . > /out/callers-narrowed.txt
for s in shadowed run reflect loadByName loadAny dispatch; do q node "$s" -p .; done > /out/nodes.txt
$CG explore "who calls parse_config" -p . > /out/explore-cli.txt
CODEGRAPH_NO_DAEMON=1 node $S/codegraph/mcp.mjs $CG /tmp/a '[{"list":true}]' > /out/mcp-tools.txt
node $S/codegraph/mcp.mjs $CG /tmp/a '[{"call":{"query":"who calls parse_config"}}]' > /out/explore-mcp.txt

# Same source at a different absolute root, then a repeat query on one index.
fresh /tmp/deeper/er/b; cd /tmp/deeper/er/b; $CG init . >/dev/null 2>&1
dump /tmp/deeper/er/b > /tmp/dump-b.txt
$CG explore "who calls parse_config" -p . > /tmp/explore-b.txt
q callers parse_config -j -p . > /tmp/callers-b.txt
q callers parse_config -j -p . > /tmp/callers-b2.txt
{
  diff /out/dump.txt /tmp/dump-b.txt >/dev/null && echo "dump across roots: identical" || echo "dump across roots: DIFFERENT"
  diff /out/explore-cli.txt /tmp/explore-b.txt >/dev/null && echo "explore across roots: identical" || echo "explore across roots: DIFFERENT"
  diff /out/callers-parse_config.txt /tmp/callers-b.txt >/dev/null && echo "callers across roots: identical" || echo "callers across roots: DIFFERENT"
  diff /tmp/callers-b.txt /tmp/callers-b2.txt >/dev/null && echo "callers repeated: identical" || echo "callers repeated: DIFFERENT"
} > /out/determinism.txt

# Freshness: rename, delete a caller, delete a file, add a file.
fresh /tmp/f; cd /tmp/f; $CG init . >/dev/null 2>&1
edit() {
  sed -i 's/def parse_config/def parse_settings/' py/config.py
  sed -i '/^pub fn load() -> usize {/,/^}/d' rs/src/app.rs
  rm py/crlf.py
  printf 'from legacy import parse_config\n\n\ndef added():\n    return parse_config("n")\n' > py/added.py
}
edit
{
  echo "--- before sync"; q callers parse_config -j -p .; q status .
  echo "--- explore before sync"; $CG explore "who calls parse_config" -p . | head -40
  echo "--- sync"; q sync -q .
  echo "--- after sync"; q callers parse_config -j -p .; q callers parse_settings -j -p .
} > /out/freshness.txt
dump /tmp/f > /tmp/dump-inc.txt
{ echo "--- call edges into parse_config after the rename"; grep -- "-calls-> .* parse_config " /tmp/dump-inc.txt; echo "--- unresolved references"; sed -n "/^## unresolved_refs/,\$p" /tmp/dump-inc.txt; } >> /out/freshness.txt
fresh /tmp/g; cd /tmp/g; edit; $CG init . >/dev/null 2>&1; dump /tmp/g > /tmp/dump-clean.txt
diff /tmp/dump-clean.txt /tmp/dump-inc.txt > /out/incremental-vs-clean.diff && echo "incremental == clean" >> /out/determinism.txt || echo "incremental != clean, see incremental-vs-clean.diff" >> /out/determinism.txt

# A running MCP server: edit, query at once, query again after the watcher.
fresh /tmp/w; cd /tmp/w; $CG init . >/dev/null 2>&1
node $S/codegraph/mcp.mjs $CG /tmp/w '[{"sleep":3000},{"write":["/tmp/w/py/legacy.py","\n\ndef added_late():\n    return parse_config(\"z\")\n"]},{"call":{"query":"added_late parse_config legacy"}},{"sleep":5000},{"call":{"query":"added_late"}}]' > /out/watcher.txt

# Scope: links out of the root, odd path names, and projectPath from another project.
mkdir -p /tmp/outside; printf 'def zz_outside_marker():\n    return "OUTSIDE-BODY"\n' > /tmp/outside/secret.py
fresh /tmp/s; cd /tmp/s
ln -s /tmp/outside/secret.py py/link_file.py; ln -s /tmp/outside py/link_dir
mkdir -p "py/sp ace"; printf 'def zz_unicode_path():\n    return 2\n' > "py/sp ace/ünï.py"
$CG init . >/dev/null 2>&1
{ $CG files -p .; q query zz_outside_marker -j -p .; q node zz_outside_marker -p .; q node -f py/link_file.py -p .; q explore "py/link_file.py zz_outside_marker" -p .; q query zz_unicode_path -j -p .; } > /out/scope.txt 2>&1
{ echo "occurrences of the outside file body in answers: $(grep -c OUTSIDE-BODY /out/scope.txt)"; } >> /out/scope.txt
fresh /tmp/other; cd /tmp/other; printf 'def zz_other_project():\n    return 3\n' > py/other.py; $CG init . >/dev/null 2>&1
fresh /tmp/home-project; cd /tmp/home-project; $CG init . >/dev/null 2>&1
node $S/codegraph/mcp.mjs $CG /tmp/home-project '[{"call":{"query":"zz_other_project","projectPath":"/tmp/other"}}]' > /out/cross-project.txt 2>&1

# Nothing from the repository ran, and what was written under HOME.
{
  echo "markers:"; find /tmp -name BUILD_MARKER -o -name INSTALL_MARKER
  echo "files under HOME with telemetry disabled:"; (cd /tmp/h && find . -type f | sort)
  echo "default telemetry state with a clean HOME and no override:"
  env -u CODEGRAPH_TELEMETRY -u DO_NOT_TRACK HOME=/tmp/h2 $CG telemetry status
} > /out/execution-telemetry.txt 2>&1
