# Contributing to zexplore

Read the [architecture](docs/architecture.md) and [milestones](docs/milestones.md). Early contributions can improve the contracts, example fixtures and acceptance tests. Start with a labelled fixture containing two similarly named symbols. Document the expected callers and the cases where the parser cannot resolve an edge.

For a behaviour change, describe the use case, identify the milestone and relevant EXP IDs, and explain how a reviewer can reproduce the result. Include a representative failure case. Use synthetic fixtures or data you have permission to share. Keep security reports private as described in [SECURITY.md](SECURITY.md).

Keep IDs stable. When changing an obligation materially, allocate a new ID, retain the old entry with a successor link and update both documents in the same pull request. Report unknown or unsupported results explicitly.

Contributions are accepted under the [Apache License 2.0](LICENSE).

## Development

You need Rust through [rustup](https://rustup.rs), which reads the compiler version from [rust-toolchain.toml](rust-toolchain.toml), plus Git and a C toolchain. There are two Cargo workspaces, each with its own lock file: the one at the root and `corpus/repos/verify`.

| Crate | Purpose | Owner |
| --- | --- | --- |
| [zexplore](crates/zexplore/src/lib.rs) | The product: requests, results and, later, the query engine | explore-graph |
| [zexplore-index](crates/zexplore-index/src/lib.rs) | The product: snapshot identity, the change check and, later, the index store and updater | explore-index; change check, explore-graph |
| [zexplore-syntax](crates/zexplore-syntax/src/lib.rs) | The product: facts from one file and, later, the parsers and resolver. It may not depend on SQLite, open files or know the other two. | explore-parsers |
| [zexplore-eval](crates/zexplore-eval/README.md) | Evaluation tool, not the product: checks fixtures, counts usage, runs isolated agent sessions and grades answers | explore-harness; grading, explore-eval; scheduling, explore-research |
| [zexplore-ask](crates/zexplore-ask/README.md) | Evaluation tool, not the product: asks the engine many questions for the accuracy scorers | explore-eval |
| [zexplore-search-control](crates/zexplore-search-control/README.md) | Evaluation tool, not the product: the literal-search control arm | explore-harness |
| [zexplore-corpus](docs/evaluation/corpus.md) | Rebuilds and checks the pinned evaluation corpus | explore-corpus |

Owners are roles in the project's squad. So far the product crates hold types and the listing of a worktree's files. Nothing indexes or answers yet. Dependencies go one way: `zexplore` may use `zexplore-index`, and both may use `zexplore-syntax`.

**Build and test.** Follow [Check it alone](crates/zexplore-eval/README.md#check-it-alone), which works from a fresh clone with no account. It passes `--no-default-features` to leave out the tests in `crates/zexplore-eval/tests/session.rs` and `tests/study.rs`, because they start real sandboxes and need bubblewrap. On Linux with bubblewrap installed, `cargo test --workspace --locked` runs them too.

**After a merge.** The `standalone` workflow runs [standalone.toml](standalone.toml) on a push to `main`, not on a pull request, so no check of a pull request shows its failure. Whoever merges a pull request looks at its run on `main` afterwards.

**Lint and format.**

```sh
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo clippy --all-targets --locked --manifest-path corpus/repos/verify/Cargo.toml -- -D warnings
cargo fmt --all --check
cargo fmt --check --manifest-path corpus/repos/verify/Cargo.toml
```

**Other checks.** See how to [verify the pinned corpus](docs/evaluation/corpus.md), which needs a network, and how to [check the labelled fixtures](docs/design/graph-semantics.md#checking-them).

Decisions are recorded in [docs/decisions](docs/decisions).

Code under [spikes](spikes), including the crates `zx-parser-spike` (explore-parsers) and `storage-spike` (explore-index), is experimental and not maintained.

## Release steps for written places

Before a release, compare [EXP-COV-004](docs/requirements.md#exp-cov-004) and its rules number with the previous release. Check that the number has increased for every fix to a case where the statement could wrongly say true. If the number goes up, zexplore's maintainers tell the maintainers of products that read the field the new number, what was wrong and which release fixes it. Put the same three facts in the release notes.
