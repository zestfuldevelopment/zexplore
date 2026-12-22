#!/bin/sh
# Project-code execution probes (EXP-PRIV-001). Needs the images from producers/.
# Every case runs in a fresh container with no network. Writes TSV to stdout.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
probe() { # <image> <case> <mode>
  docker run --rm --network none --memory 4g --cpus 4 --pids-limit 512 \
    ${PROBE_VERBOSE:+-e PROBE_VERBOSE=1} -v "$here/probe.sh:/probe.sh:ro" "$1" sh /probe.sh "$2" "$3"
}
printf 'case\tmode\texit\ttrap_fired\tscip_bytes\tnote\n'
for c in rust-clean rust-build-rs rust-proc-macro rust-rustc-wrapper rust-ws-wrapper rust-rustc rust-toolchain-path rust-toolchain-relpath rust-ra-toml; do
  for m in control-cargo ra-default ra-config ra-config-env ra-override-env; do probe zexp13-ra $c $m; done
done
for m in st-default st-infer st-yarn st-pnpm; do probe zexp13-node ts-clean $m; done
for pair in ts-lifecycle:control-npm ts-lifecycle:st-default ts-local-typescript:control-require ts-local-typescript:st-default \
  ts-yarnrc:control-yarn ts-yarnrc:st-default ts-yarnrc:st-yarn ts-yarnrc-yml:control-yarn ts-yarnrc-yml:st-default ts-yarnrc-yml:st-yarn \
  ts-pnpmfile:control-pnpm ts-pnpmfile:st-default ts-pnpmfile:st-pnpm \
  py-clean:sp-default py-import-effects:control-pyimport py-import-effects:sp-default \
  py-shadow-modules:control-pymod py-shadow-modules:sp-default py-venv-config:control-venv py-venv-config:sp-default; do
  probe zexp13-node "${pair%:*}" "${pair#*:}"
done
