# CodeGraph probes (ZEXP-12)

Scripts and recorded output behind [the evaluation](../../docs/evaluation/spannercg-codegraph.md). Only CodeGraph is executed here. No SpannerCG code or Spanner Omni image is run by anything in this directory.

## Requirements

Docker, and Node with npm on the host for the install step only. The probes run in a container with `--network none`, so they cannot reach your network or your agent configuration.

## Install into a scratch prefix

Run from this directory. `SCRATCH` must be outside the repository.

```sh
export SCRATCH=$(mktemp -d)
mkdir -p "$SCRATCH/home" "$SCRATCH/npm-cache" "$SCRATCH/prefix"
env -i PATH="$PATH" HOME="$SCRATCH/home" npm_config_cache="$SCRATCH/npm-cache" \
  DO_NOT_TRACK=1 CODEGRAPH_TELEMETRY=0 \
  npm install --prefix "$SCRATCH/prefix" --ignore-scripts --no-audit --no-fund \
  @colbymchenry/codegraph@1.6.7
docker pull node@sha256:57701ab7c5e907b8a28c043c4ae5dad66156fc2016bc05602f07d688cf2c0202
```

Do not run `codegraph install`. It edits agent configuration.

## Run

```sh
# Behaviour on the labelled fixture (labels: expected.md)
./codegraph/run-probe.sh "$SCRATCH/prefix" "$SCRATCH/out"

# Pinned public repository
git clone --depth 1 --branch 14.1.1 https://github.com/BurntSushi/ripgrep "$SCRATCH/ripgrep"
git -C "$SCRATCH/ripgrep" rev-parse HEAD   # 4649aa9700619f94cf9c66876e9549d83420e16c
./codegraph/run-measure.sh "$SCRATCH/prefix" "$SCRATCH/ripgrep" "$SCRATCH/measure.txt"
MODE=atomicity ./codegraph/run-measure.sh "$SCRATCH/prefix" "$SCRATCH/ripgrep" "$SCRATCH/atomicity.txt"
```

## Score against the shared fixtures

```sh
./codegraph/run-shared.sh "$SCRATCH/prefix" ../../corpus/fixtures "$SCRATCH/shared.txt"
```

[`score.mjs`](codegraph/score.mjs) indexes a copy of each fixture, matches definitions to labels by position, and compares call edges, depth-1 `callers` answers and depth-3 `impact` answers. It supports EXP-ACC-001 to EXP-ACC-004 and EXP-COV-003 and verifies none of them.

## Reproducing the rebuild defect

The `atomicity` run does this under several conditions. By hand, on an indexed checkout of the pinned ripgrep, with GNU `timeout`:

```sh
codegraph init .
codegraph callers search_parallel -j -p .           # total 1
timeout -s KILL 0.7 codegraph index -q .            # interrupt a full rebuild
codegraph callers search_parallel -j -p .           # exit 0, but a false answer
codegraph status --strict .                         # exit 1: the only sign seen
codegraph sync -q .                                 # repairs it
codegraph callers search_parallel -j -p .           # total 1 again
```

The false answer is either `Symbol "search_parallel" not found` or `"total": 0, "truncated": false`, depending on how far the rebuild got. Try delays from 0.3 to 1.3 s. Use `timeout` rather than `kill $!`: through the npm launcher, `kill` stops only the launcher and the rebuild finishes.

The defect also appeared without a kill: with `codegraph callers` running repeatedly, some rebuilds exited 1 with `database is locked` and left an empty index. This is timing dependent. Two runs on this host saw it in 2 of 10 and 1 of 10 rounds; the second is the one recorded here.

## Recorded output

[`results/codegraph/`](results/codegraph/) holds the output of one run of each script on 2026-12-22 (Linux aarch64). Node IDs and `updatedAt` values may differ between runs, and timings will.
