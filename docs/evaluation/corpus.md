# Evaluation corpus

[Architecture](../architecture.md) · [Requirements](../requirements.md) · [Verification](../verification-matrix.md)

The ZE-M0 corpus for [EXP-COV-001](../requirements.md#exp-cov-001) and [EXP-PLAT-001](../requirements.md#exp-plat-001):
public repositories at fixed commits, with questions answered from source before any tool is measured.
The matrix entries stay Pending until this evidence is reviewed.

| Path | Holds |
| --- | --- |
| `corpus/repos/<id>/manifest.json` | URL, commit, licence and digest (ZE-M0 manifest schema) |
| `corpus/repos/selection.json` | Why each repository was chosen, counts, agent instruction files |
| `corpus/repos/corpus.lock.json` | Hash of every manifest, question and task file |
| `corpus/repos/verify/` | Rust tool that rebuilds and checks all of the above |
| `corpus/questions/` | Questions with expected answers, and coding tasks |
| `corpus/perf/` | [The fixed query list](../../corpus/perf/README.md) for the speed target |
| `corpus/planted/` | [Answers with known grades](../../corpus/planted/README.md) that test the graders |

No third-party source is stored here.

## Repositories

Observed 2026-12-22. Physical lines in files of the primary language, tests included: small < 10000, medium < 100000, large >= 100000.

| Repository | Language | Size | Files | Text lines | Primary files / lines | Licence | Well known | Created |
| --- | --- | --- | ---: | ---: | ---: | --- | --- | --- |
| [cargo-codesign-rs](https://github.com/sassman/cargo-codesign-rs) | rust | small | 84 | 11,196 | 34 / 7,620 | MIT OR Apache-2.0 | no | 2026-03-07 |
| [tellus](https://github.com/tellus-rs/tellus) | rust | medium | 319 | 124,790 | 160 / 98,334 | Apache-2.0 | no | 2026-08-04 |
| [tokio](https://github.com/tokio-rs/tokio) | rust | large | 900 | 209,785 | 824 / 197,486 | MIT | **yes** | 2016-09-09 |
| [vercel-error](https://github.com/vercel-labs/error) | typescript | small | 96 | 11,173 | 42 / 5,640 | MIT | no | 2026-05-13 |
| [glm-acp-agent](https://github.com/natchster/glm-acp-agent) | typescript | medium | 101 | 42,769 | 83 / 39,878 | Apache-2.0 | no | 2026-04-27 |
| [vue-core](https://github.com/vuejs/core) | typescript | large | 705 | 208,245 | 493 / 172,897 | MIT | **yes** | 2018-06-12 |
| [chibi-yomi](https://github.com/simulacra-inc/chibi-yomi) | python | small | 46 | 15,806 | 27 / 3,129 | Apache-2.0 | no | 2026-11-24 |
| [s7commplus](https://github.com/gijzelaerr/s7commplus-python) | python | medium | 257 | 76,944 | 174 / 63,408 | MIT | no | 2026-09-17 |
| [django](https://github.com/django/django) | python | large | 7,109 | 1,125,999 | 2,943 / 533,906 | BSD-3-Clause | **yes** | 2012-04-28 |

| Id | Commit | tree_sha256 | Why |
| --- | --- | --- | --- |
| cargo-codesign-rs | `3ccc786f1a6eec5f717fc4202270f7d40030af53` | `303b1435eb53c240c6d68d57ad02b82d9d1465f9809289cc8bb306f431f8660e` | Small, little-known CLI crate. Per-platform modules with parallel names for lookup and ambiguity questions. |
| tellus | `4217873c55f843fd1ebbf17e2c08308caea69a94` | `204dbba24cf8be5a5f4871ba5435eabdccc0c020c4540c44dbd892fc0cbc878e` | Medium, recent actor framework in a multi-crate workspace. Traits, generics and message dispatch give cross-file and ambiguous cases. |
| tokio | `5215cd5653846f36a767c8a8e3da9801a5fc750a` | `735ab47b555f7f455d5f191291fe780f4861261ffc268ae71b2f6cbbee4373a2` | Large, well-known async runtime. Feature gates and macros give cases that syntax alone cannot settle. |
| vercel-error | `4cc0518fe9b3e967252e078fd7e0b44cef51ca2f` | `bc20e14d5093677b7f53cbf8a1a961894f3231ae72d5496eda5f2b67a380f637` | Small, recent, little-known library with subpath entry points and re-exports. |
| glm-acp-agent | `b0d89f90b56cb9673861b5a38a49eaff6497f410` | `a09d2ed31729677f5254b7904c563ff98e82a80d221d6356c4dcf0a02c977fe3` | Medium, recent agent adapter with a long tool path and runtime tool-name dispatch. |
| vue-core | `132459294e814399d3e9e9f8f0fb8cc5bd30a4e2` | `757b4df8d7ec131ec9cd24de6e6ea440d4400af7ad58510f30633412d1f3395f` | Large, well-known monorepo with cross-package imports and overloads. |
| chibi-yomi | `ed5ebba7e4efe26f8cc51f1da48443aa7d1a0b49` | `7d7382067713c7c71fcb1ea1887834b3373e51705fe457e1f5df6aaa881e0803` | Small, very recent, little-known ML package. Created after most current model cutoffs are likely to fall. |
| s7commplus | `fc35abe41f8e5732b458eaab290840dc0cb1a847` | `00aeff5bb1439ed105538c6ed54ce1933b1a5179fe2271d29ef0d6f9dceadbcf` | Medium, recent repository of a little-known protocol library. Sync and async classes share method names. Parts are ports of older code, so its contents may be in training data. |
| django | `bb4be85f88aa6535bcebf2cf2f7ea5661d8b45b5` | `196165687fd2e49c02c3445803299f5dc2af2108ce8368d35ffd913d24fc91e8` | Large, well-known framework with string-based and metaclass-driven dispatch. |

## Rebuild and check

Needs Git, network access to GitHub on first use and the pinned Rust toolchain. Nothing from a corpus
repository is built or run.

```sh
cargo run --release --manifest-path corpus/repos/verify/Cargo.toml -- --cache <dir> verify
```

`verify` fetches each pinned commit into `<dir>`, then checks `tree_sha256`, file counts, exclusions,
selection counts, every citation and its anchor, absent names, required facts, ranks, canaries, task check
files, committed reference patches and the lock. `write` recomputes the derived fields after an edit.
`export <id> <dir>` writes one repository's source without Git metadata.

`tree_sha256` follows [the graph semantics](../design/graph-semantics.md): SHA-256 over
`<file sha256>  <path>` lines of blob bytes, so checkout line endings and case folding cannot change it.

## The frozen key

`corpus.lock.json` hashes every manifest, the selection record, and every question, task, check and
reference file. `corpus_sha256` changes when any label or unsupported marker changes. The protocol's step 1
digest also covers the screening and grading instructions, five files in this order:

```sh
P=crates/zexplore-eval/prompts
cargo run --release --manifest-path corpus/repos/verify/Cargo.toml -- --cache <dir> freeze \
  $P/grade-quality.md $P/grade-review.md $P/grade-support.md $P/question.txt $P/screen.txt
```

`zexplore-eval study freeze` prints the same value. The protocol is not part of it: each run records
`protocol_commit`.

### Recorded digests

| Recorded | From `main` | Covers | SHA-256 |
| --- | --- | --- | --- |
| 2026-12-22 | `fc498b7` | Step 1 answer key, as above | `012085864c84f4bc2f8fb839d590fe2d90f95b8b7d5d2b8b18528f793f29085b` |
| 2026-12-22 | `fc498b7` | [Planted answers](../../corpus/planted/README.md), `freeze` over their four files | `0374023ebe8cc475b8b39e72b2a0026a0f65f775518d7f1ff60ac05d46aafed3` |

A correction to a label or an instruction gets a new row. An old row is never edited.

## Rules for measured runs

The answers are public, so the runner and protocol have to keep them from the agent under test:

- A run sees only an export of its target repository at the pinned commit. No zexplore checkout, no
  `corpus/` directory, no Git metadata.
- A run can reach only the model provider.
- Every answer file carries a unique `zxcanary-` string. Search transcripts for it.
- Never show a model the `answer`, `required_facts` or check files of a question it will be measured on.

## Contamination and confounds

- tokio, vue-core and django are well known and probably in training data. The other six are marked
  little known from their age and star count. Whether any model trained on them is unknown.
- s7commplus is a recent repository that includes ports of older code.
- Once merged, the answers themselves can enter later training data.
- tellus, vercel-error, chibi-yomi, s7commplus and django contain agent instruction files, listed in
  `selection.json`. An agent may load them automatically. Every arm must treat them the same way.
  vercel-error also has a `.codex/setup.sh`.

## Questions

| Repository | Cross-file | Ambiguous | Lookup | Absent | Pilot | Session |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| cargo-codesign-rs | 5 | 3 | 2 | 1 | 1 | 3 |
| tellus | 4 | 3 | 2 | 2 | 1 | 3 |
| tokio | 5 | 4 | 2 | 1 | 0 | 3 |
| vercel-error | 4 | 2 | 2 | 1 | 0 | 3 |
| glm-acp-agent | 5 | 3 | 1 | 2 | 0 | 3 |
| vue-core | 4 | 4 | 2 | 1 | 1 | 3 |
| chibi-yomi | 4 | 3 | 2 | 1 | 0 | 0 |
| s7commplus | 5 | 3 | 1 | 2 | 0 | 3 |
| django | 4 | 3 | 2 | 1 | 1 | 3 |
| **Total** | 40 | 28 | 16 | 12 | 4 | 24 |

The first four number columns are the study set. Each question has a prompt, an answer, required facts,
claims that make an answer wrong, and cited line ranges with an anchor string. Ambiguous questions list
candidates. 14 of the 28 ambiguous study questions are marked undecidable from source, with a reason.
Absent questions list names that occur nowhere in the snapshot.

**Ranking.** Each study question has a fixed rank within its class. Languages take turns, repositories take
turns within a language, and the order within a repository is the SHA-256 of the question id, so no one
chooses it. The first 28 cross-file, 20 ambiguous, 12 lookup and 12 absent form the initial selection: at
most 6 broad questions per repository and two thirds of them from little-known ones. Replacements follow
section 9.1 of [the protocol](protocol.md), which keeps the class and, where a spare exists, the language.

## Second derivation

On 2026-12-22 a second agent answered 29 of the 124 questions again without seeing the labels. The
sample is each repository's highest-ranked cross-file question, highest-ranked ambiguous question and
highest-ranked lookup or absent question, plus `django-07` and `chibi-yomi-07`, which their authors had
flagged. Its answers are in [rederivation.json](../../corpus/questions/review/rederivation.json).

Judged by the corpus author, all 29 reached the label's conclusion, agreed on whether the source decides
it and made no listed wrong claim. The differences were in detail and wording:

- `glm-acp-agent-02` and `s7commplus-04` omitted a then-required fact that the prompt did not ask for.
  Grading requires every required fact, so this would have failed correct answers. The author then
  reread the labels against their prompts and narrowed the required facts of 65 questions to what each
  prompt asks. 14 of those are in the sample.
- `chibi-yomi-05` could be read as including indirect callers, and `cargo-codesign-rs-07` assumed that
  every signing run looks in `.signing-tools`. Both prompts were reworded and not derived again.
- `cargo-codesign-rs-09` pointed out that `--verbose` still echoes the failed command's stderr. The label
  answer now says so.

Review of the pull request then compared the prompt and required facts of the 51 narrowed lists outside
the sample, with targeted source checks, and found four labels that would mis-grade:

- `tokio-11` had lost the slot count for targets that are not 64-bit.
- `tokio-02` assumed Tokio's default features include the file and stdio APIs. The default set is empty.
- `vue-core-13` asked how many times a job runs and answered with the limit constant, 100. The job can
  run 101 times. The prompt now asks for the constant.
- `django-13` required mail delivery when `DEBUG` is false. `ADMINS` is empty by default, so none is sent.

These four were not derived again.

The second agent was from the same model family as the authors, and its blinding was an instruction, not
a sandbox. It reported reading only the exported sources and the prompts. Its session also loaded
`AGENTS.md`, commit titles and ticket notes, which it reported held no answers.

On 2026-12-22 five helper agents with `claude-sonnet-5-6` worked on the corpus: three drafted the
candidate questions for Rust, TypeScript and Python, one answered the 29 questions above without the
labels, and one marked the 40 [planted answers](../../corpus/planted/README.md) without the marks.
Together they used 72,224,490 tokens, of which 68,946,342 were cache reads, as counted from the session
transcripts.

## Coding tasks

| Task | Change | Reference patch committed |
| --- | --- | --- |
| cargo-codesign-rs-t1 | `cargo codesign status` accepts the global `--json` flag but ignores it | no, hash only |
| cargo-codesign-rs-t2 | `cargo codesign update` reads the private key from `UPDATE_SIGNING_KEY` unless `--key-env` is given, even when sign.toml names … | no, hash only |
| chibi-yomi-t1 | Let sentences with nothing to read be skipped instead of failing the whole batch | no, hash only |
| django-t1 | Add a `--namespace NAME` option to the `listurls` management command that lists only the URL patterns inside that URL namespace | no, hash only |
| django-t2 | Add a fetch mode `FETCH_WARN`, importable from `django.db.models` and usable with `QuerySet.fetch_mode()` | no, hash only |
| glm-acp-agent-t1 | Add an environment variable ACP_GLM_DISABLED_TOOLS: a comma-separated list of built-in tool names to turn off (surrounding … | yes |
| s7commplus-t1 | Add `add_write_listener(listener)` to the server emulator `S7CommPlusServer` | no, hash only |
| tellus-t1 | Recovery of an event-sourced actor in tellus reads events from the store in pages of a fixed size, 512 | no, hash only |
| tokio-t1 | Add `pub fn skip_to_latest(&mut self) -> u64` to `tokio::sync::broadcast::Receiver<T>` | yes |
| vercel-error-t1 | Add an optional `retryAfterSeconds?: number` option to the second argument of errorResponse() (ErrorResponseOptions) | yes |
| vercel-error-t2 | Add a function `getCauseChain(error: unknown): unknown[]` and export it from the package root entry (src/index.ts) | yes |
| vue-core-t1 | Add `onScopePause(fn: () => void, failSilently?: boolean)` and `onScopeResume(fn: () => void, failSilently?: boolean)`, alongside … | yes |

Each task file records its container image, setup and offline check command, and the observed results: the
check fails on the pinned source and passes with the author's reference solution (2026-12-22, Linux
aarch64). References that remove lines would copy third-party source, so only their SHA-256 is recorded.
A reviewer cannot rerun those passing results from this repository.
