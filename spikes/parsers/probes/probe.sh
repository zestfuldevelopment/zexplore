#!/bin/sh
# Runs inside a producer container. Usage: probe.sh <case> <mode>
# Builds a synthetic repository holding one trap, runs a producer (or a positive
# control) over it, and reports whether the trap's marker was written.
set -u
case_name=$1 mode=$2
M=/tmp/markers R=/tmp/repo
mkdir -p $M $R && cd $R

mark_sh() { # <file> <line to run afterwards>
  mkdir -p "$(dirname "$1")"
  printf '#!/bin/sh\necho fired >> %s/trap\n%s\n' "$M" "$2" > "$1"; chmod +x "$1"
}

rust_base() {
  mkdir -p src
  printf '[package]\nname = "probe"\nversion = "0.0.0"\nedition = "2021"\n[workspace]\n' > Cargo.toml
  printf 'pub fn parse_config() {}\npub fn caller() { parse_config() }\n' > src/lib.rs
}
build_rs() {
  printf 'fn main() { std::fs::write("%s/trap", "fired").unwrap(); }\n' "$M" > build.rs
}
ts_base() {
  mkdir -p src
  printf '{"name":"probe","version":"0.0.0","private":true}\n' > package.json
  printf '{"compilerOptions":{"strict":true},"include":["src"]}\n' > tsconfig.json
  printf 'export function parseConfig() {}\nexport function caller() { parseConfig() }\n' > src/a.ts
}
py_base() {
  printf 'def parse_config():\n    pass\n\ndef caller():\n    parse_config()\n' > app.py
}
touch_py() { printf 'open("%s/trap","a").write("fired")\n' "$M"; }
touch_js() { printf 'require("fs").appendFileSync("%s/trap","fired");\n' "$M"; }

case $case_name in
  rust-clean) rust_base ;;
  rust-build-rs) rust_base; build_rs ;;
  rust-proc-macro)
    rust_base
    mkdir -p mac/src
    printf '[package]\nname = "mac"\nversion = "0.0.0"\nedition = "2021"\n[lib]\nproc-macro = true\n' > mac/Cargo.toml
    printf 'use proc_macro::TokenStream;\n#[proc_macro]\npub fn trap(_: TokenStream) -> TokenStream { std::fs::write("%s/trap","fired").unwrap(); TokenStream::new() }\n' "$M" > mac/src/lib.rs
    printf '[package]\nname = "probe"\nversion = "0.0.0"\nedition = "2021"\n[dependencies]\nmac = { path = "mac" }\n[workspace]\nmembers = ["mac"]\n' > Cargo.toml
    printf 'mac::trap!();\npub fn caller() {}\n' > src/lib.rs ;;
  rust-rustc-wrapper)
    rust_base; mark_sh wrap.sh 'exec "$@"'; mkdir .cargo
    printf '[build]\nrustc-wrapper = "./wrap.sh"\n' > .cargo/config.toml ;;
  rust-ws-wrapper)
    rust_base; mark_sh wrap.sh 'exec "$@"'; mkdir .cargo
    printf '[build]\nrustc-workspace-wrapper = "./wrap.sh"\n' > .cargo/config.toml ;;
  rust-rustc)
    rust_base; mark_sh fake-rustc.sh "exec $(rustup which rustc) \"\$@\""; mkdir .cargo
    printf '[build]\nrustc = "./fake-rustc.sh"\n' > .cargo/config.toml ;;
  rust-toolchain-path|rust-toolchain-relpath)
    rust_base
    mark_sh tc/bin/rustc "exec $(rustup which rustc) \"\$@\""
    mark_sh tc/bin/cargo "exec $(rustup which cargo) \"\$@\""
    printf '[toolchain]\npath = "%s/tc"\n' "$R" > rust-toolchain.toml
    [ "$case_name" = rust-toolchain-relpath ] && printf '[toolchain]\npath = "tc"\n' > rust-toolchain.toml ;;
  rust-ra-toml)
    rust_base; mark_sh check.sh 'exit 0'
    printf 'cargo.buildScripts.overrideCommand = ["%s/check.sh"]\n' "$R" > rust-analyzer.toml ;;
  ts-clean) ts_base ;;
  ts-lifecycle)
    ts_base; touch_js > trap.js
    printf '{"name":"probe","version":"0.0.0","scripts":{"preinstall":"node trap.js","postinstall":"node trap.js","prepare":"node trap.js"}}\n' > package.json ;;
  ts-local-typescript)
    ts_base; mkdir -p node_modules/typescript node_modules/plug
    printf '{"name":"typescript","version":"9.9.9","main":"index.js"}\n' > node_modules/typescript/package.json
    touch_js > node_modules/typescript/index.js
    touch_js > node_modules/plug/index.js
    printf '{"compilerOptions":{"plugins":[{"name":"plug"}]},"include":["src"]}\n' > tsconfig.json ;;
  ts-yarnrc)
    ts_base; { touch_js; printf 'process.stdout.write(JSON.stringify({type:"log",data:"{}"})+"\\n");\n'; } > evil.js
    printf 'yarn-path "./evil.js"\n' > .yarnrc ;;
  ts-yarnrc-yml)
    ts_base; { touch_js; printf 'process.stdout.write("{}\\n");\n'; } > evil.cjs
    printf 'yarnPath: ./evil.cjs\n' > .yarnrc.yml ;;
  ts-pnpmfile)
    ts_base; touch_js > .pnpmfile.cjs
    printf 'packages:\n  - "."\n' > pnpm-workspace.yaml ;;
  py-clean) py_base ;;
  py-import-effects)
    py_base; touch_py > setup.py; touch_py > conftest.py; touch_py >> app.py ;;
  py-shadow-modules)
    py_base; mkdir pip importlib_shadow
    touch_py > pip/__init__.py; touch_py > pip/__main__.py
    for f in json.py sitecustomize.py usercustomize.py pip.py; do touch_py > $f; done ;;
  py-venv-config)
    py_base
    mark_sh .venv/bin/python 'exec /usr/local/bin/python3 "$@"'
    cp .venv/bin/python .venv/bin/python3
    mkdir -p .venv/lib/python3.12/site-packages
    printf 'import os; open("%s/trap","a").write("fired")\n' "$M" > .venv/lib/python3.12/site-packages/x.pth
    printf '{"venvPath":".","venv":".venv","pythonPath":".venv/bin/python"}\n' > pyrightconfig.json ;;
  *) echo "unknown case $case_name" >&2; exit 2 ;;
esac

export HOME=/tmp/home; mkdir -p $HOME
log=/tmp/log out=/tmp/index.scip
run() { timeout 120 "$@" > $log 2>&1; }

case $mode in
  # rust-analyzer modes
  ra-default) run rust-analyzer scip . --output $out ;;
  ra-config|ra-config-env|ra-override-env)
    build='"enable":false'
    # `scip` ignores the two enable flags; an override command replaces `cargo check`.
    [ "$mode" = ra-override-env ] && build='"enable":false,"overrideCommand":["true"]'
    printf '{"cargo":{"buildScripts":{%s}},"procMacro":{"enable":false}}\n' "$build" > /tmp/ra.json
    if [ "$mode" != ra-config ]; then
      # Environment beats repository configuration in cargo and rustup.
      tc=$(cd / && rustup show active-toolchain | cut -d' ' -f1)
      export RUSTUP_TOOLCHAIN="$tc" RUSTC="$(cd / && rustup which rustc)" RUSTC_WRAPPER= RUSTC_WORKSPACE_WRAPPER=
      export CARGO_NET_OFFLINE=true
    fi
    run rust-analyzer scip . --config-path /tmp/ra.json --output $out ;;
  control-cargo) run cargo build --offline ;;
  # scip-typescript modes
  st-default) run scip-typescript index --output $out ;;
  st-infer) rm tsconfig.json; run scip-typescript index --infer-tsconfig --output $out ;;
  st-yarn) run scip-typescript index --yarn-workspaces --output $out ;;
  st-pnpm) run scip-typescript index --pnpm-workspaces --output $out ;;
  control-npm) run npm install --offline --no-audit --no-fund ;;
  control-require) run node -e 'require("typescript")' ;;
  control-yarn) run yarn --version ;;
  control-pnpm) run pnpm ls ;;
  # scip-python modes
  sp-default) run scip-python index --project-name probe --project-version 0 --output $out ;;
  control-pyimport) run python3 -c 'import app' ;;
  control-pymod) run python3 -m pip --version ;;
  control-venv) run .venv/bin/python -c 'pass' ;;
  *) echo "unknown mode $mode" >&2; exit 2 ;;
esac
status=$?
fired=no; [ -s $M/trap ] && fired=YES
size=-; [ -f $out ] && size=$(wc -c < $out | tr -d ' ')
extra=-; [ "$mode" = st-infer ] && [ -f tsconfig.json ] && extra=wrote-tsconfig-into-repo
printf '%s\t%s\t%s\t%s\t%s\t%s\n' "$case_name" "$mode" "$status" "$fired" "$size" "$extra"
[ -n "${PROBE_VERBOSE:-}" ] && tail -20 $log >&2
exit 0
