# Tree-sitter and SCIP as index inputs (ZEXP-13)

Evidence for EXP-ACC-001 to 004 and 006, EXP-COV-002, EXP-PERF-002, EXP-PRIV-001 and 004, EXP-PLAT-001 and EXP-EVAL-003. explore-review approved the spike, and every matrix row stays Pending.

**Status:** Accepted by the project owner on 2026-12-22. This is a decision and not a test result.

Claims are **observed** (run for this report) unless marked **documented** (a vendor or specification says so) or **unknown**. Recommendations are marked as such.

## Conclusions

- Scoped Tree-sitter resolution pointed no call edge at a wrong target on the labelled fixtures and found 38 of 44 labelled calls. The misses need types or macro expansion. One correct edge claimed stronger evidence than its label allows.
- Matching by name alone found 38 of 44 calls too, with 32 wrong edges.
- SCIP joined to Tree-sitter call sites found 42 of 44 calls with no wrong call edge.
- SCIP is not ground truth. scip-python 0.6.8 named the wrong class at 4,030 call sites in django.
- A SCIP index can cover much less than the repository, and a producer that lost its inputs can still exit 0.
- `rust-analyzer scip` runs repository code by default. zexplore should read `.scip` files and never start a producer.
- On Windows, rust-analyzer and scip-typescript wrote paths that break the SCIP rule, and scip-python crashed.

The fixtures are small (44 labelled calls), and the scoped resolver was changed after reading them. Treat the fixture numbers as a floor check on behaviour, not as an accuracy estimate.

## What was compared

| Input | What it is |
| --- | --- |
| `name` | Tree-sitter. Every definition with the same spelling is a candidate, marked `inferred`. |
| `scoped` | Tree-sitter with lexical scope, imports and written receiver types. It emits an edge only when exactly one target remains, except for names declared twice in one scope (see Limitations). |
| SCIP alone | The producer's occurrences. SCIP has no call role, so they are scored as references. |
| SCIP + call sites | SCIP targets, with each site's kind and caller taken from Tree-sitter on the same files. |

## Versions and licences

| Component | Version | Licence (documented) |
| --- | --- | --- |
| tree-sitter | 0.27.3 | MIT |
| tree-sitter-rust | 0.24.2 | MIT |
| tree-sitter-typescript | 0.23.2 | MIT |
| tree-sitter-python | 0.25.0 | MIT |
| scip crate (reader) | 0.10.0 | Apache-2.0 |
| rust-analyzer | release 2026-12-21, 0.3.3162-standalone (93f48034d8) | MIT or Apache-2.0 |
| scip-typescript | 0.6.2 | Apache-2.0 |
| scip-python | 0.6.8 | MIT |

The grammars compile C through `cc` 1.15.0, so a build needs a C compiler.

Local host: Linux aarch64 (kernel 7.0), 20 CPUs, 121 GB RAM, Rust 1.100.1, Docker 29.6.2. The machine was shared, with a load average of about 12 to 35 during runs, so treat timings as rough. Container images pin their base digests in `spikes/parsers/producers/`.

## Repeating the results

From `spikes/parsers/`, with `<dir>` any directory outside the repository:

```sh
cargo test --release --locked
docker build -t zexp13-ra -f producers/rust.Dockerfile producers
docker build -t zexp13-node -f producers/node.Dockerfile producers

./score.sh 64a173f <dir>/score               # fixture precision and recall
./probes/run.sh > <dir>/probes.tsv           # what runs repository code
./probes/coverage.sh <dir>/coverage          # what hardened rust-analyzer loses
./probes/failures.sh <dir>/failures          # producer failure behaviour
./probes/platform.sh <dir>/platform          # do producers run natively
./probes/offline.sh <dir>/score              # fixture scores with no network

./fetch-repos.sh <dir>/repos                 # nine pinned public repositories
./repos-bench.sh <dir>/repos <dir>/bench     # parsing, incremental, resolution
./repos-scip.sh <dir>/repos <dir>/scip > <dir>/scip-cost.tsv
./compare-repos.sh <dir>/repos <dir>/scip <dir>/compare
python3 -I classify.py target/release/zx-parser-spike <dir>/repos <dir>/scip > <dir>/classification.txt
```

Recorded outputs are in `spikes/parsers/results/`. The fixtures at 64a173f are identical to those at 6024294, where the first scores were made.

## Fixtures: precision and recall

Fixtures and labels come from ZEXP-9. Each cell is `TP/FP, precision/recall`. All fixtures are labelled `exhaustive`, so false positives count.

| Language | Edge kind | Expected | `name` | `scoped` | SCIP + call sites |
| --- | --- | --: | --- | --- | --- |
| Rust | definitions | 27 | 26/0, 1.00/0.96 | 26/0, 1.00/0.96 | 27/0, 1.00/1.00 |
| Rust | calls | 17 | 13/8, 0.62/0.76 | 13/0, 1.00/0.76 | 15/0, 1.00/0.88 |
| Rust | references | 7 | 7/2, 0.78/1.00 | 7/0, 1.00/1.00 | 7/1, 0.88/1.00 |
| Rust | imports | 2 | 2/0, 1.00/1.00 | 2/0, 1.00/1.00 | 2/0, 1.00/1.00 |
| Rust | re_exports | 2 | 2/0, 1.00/1.00 | 2/0, 1.00/1.00 | 2/0, 1.00/1.00 |
| TypeScript | definitions | 23 | 23/1, 0.96/1.00 | 23/1, 0.96/1.00 | 23/1, 0.96/1.00 |
| TypeScript | calls | 12 | 11/17, 0.39/0.92 | 11/0, 1.00/0.92 | 12/0, 1.00/1.00 |
| TypeScript | references | 5 | 5/10, 0.33/1.00 | 5/0, 1.00/1.00 | 5/0, 1.00/1.00 |
| TypeScript | imports | 2 | 2/0, 1.00/1.00 | 2/0, 1.00/1.00 | 2/0, 1.00/1.00 |
| TypeScript | re_exports | 3 | 3/0, 1.00/1.00 | 3/0, 1.00/1.00 | 3/0, 1.00/1.00 |
| Python | definitions | 32 | 32/0, 1.00/1.00 | 32/0, 1.00/1.00 | 32/0, 1.00/1.00 |
| Python | calls | 15 | 14/7, 0.67/0.93 | 14/0, 1.00/0.93 | 15/0, 1.00/1.00 |
| Python | references | 4 | 4/1, 0.80/1.00 | 4/0, 1.00/1.00 | 4/0, 1.00/1.00 |
| Python | imports | 4 | 4/0, 1.00/1.00 | 4/0, 1.00/1.00 | 4/0, 1.00/1.00 |
| Python | re_exports | 2 | 2/0, 1.00/1.00 | 2/0, 1.00/1.00 | 2/0, 1.00/1.00 |

SCIP alone:

| Language | Kind | Expected | Result |
| --- | --- | --: | --- |
| Rust | definitions | 27 | 27/0, 1.00/1.00 |
| Rust | references | 28 | 27/0, 1.00/0.96 |
| TypeScript | definitions | 23 | 23/1, 0.96/1.00 |
| TypeScript | references | 22 | 22/1, 0.96/1.00 |
| Python | definitions | 32 | 32/0, 1.00/1.00 |
| Python | references | 25 | 25/0, 1.00/1.00 |

`implements` and `overrides` edges are labelled (two each in Rust and TypeScript) but not emitted by any input here, so they are not scored.

### Misses

| Input | Missed | Needs |
| --- | --- | --- |
| `scoped` | Rust definition `parse_config_fast` (`src/generated.rs:9`) | expansion |
| `scoped` | Rust calls e4, e6, e7 (`src/generated.rs:4`, `:12`, `:16`) | expansion |
| `scoped` | Rust call e31 (`src/source.rs:21`), TypeScript e28 (`src/source.ts:22`), Python e24 (`app/source.py:16`) | types |
| `name` | The Rust definition and calls e4, e6, e7; calls e17 (Rust, Python) and e16 (TypeScript) | expansion; the others are in `results/after/` |
| SCIP + call sites | Rust calls e4 and e7 (`src/generated.rs:4`, `:16`) | expansion |
| SCIP alone | Rust reference e4 | expansion |

At e7 the call is inside `format!`. SCIP has the occurrence, but Tree-sitter sees no call inside macro tokens, so the joined result is a reference, not a call.

### Counted as wrong

| Input | Site | Note |
| --- | --- | --- |
| all | TypeScript definition `src/loader.ts:27` | A local arrow function reported as a definition. The labels treat it as a local. |
| SCIP alone | `src/loader.ts:36` `handlers` | A call labelled unresolvable, scored as an untyped reference. |
| SCIP + call sites | `src/generated.rs:16` | The e7 case above. |

`name` also emits a candidate at sites with no true target; `scoped` abstained at all of them.

### Alias tokens

An edge at a label's `alias` token, to the same target, is neither a true nor a false positive; to any other target it is wrong. It does not replace the labelled site. explore-graph, who owns the labels, settled this on 2026-12-22 **after these results had been seen**, when asked about two SCIP references at re-export aliases (`src/lib.rs:10` in Rust, `src/index.ts:2` in TypeScript). It changed four SCIP reference cells above, each by one false positive, and no Tree-sitter cell. The rule is now in the Grading section of [graph semantics](../design/graph-semantics.md) under "Alias tokens" (f5668fd).

### Before the resolver saw the fixtures

The resolver was committed before the fixtures were read (4904a8d, with grader fixes in f4797dd). Four changes followed (c7a6a71). `spikes/parsers/blind-resolver.patch` reverts them, and `score.sh` scores both builds.

| Language | Kind | Input | Before | After |
| --- | --- | --- | --- | --- |
| Python | re_exports | all Tree-sitter | 0/0 of 2 | 2/0 |
| Python | imports | all Tree-sitter | 4/2 of 4 | 4/0 |
| Rust | definitions | `name`, `scoped` | 26/5 of 27 | 26/0 |
| TypeScript | references | `scoped` | 3/0 of 5 | 5/0 |
| TypeScript | references | `name` | 3/2 of 5 | 5/10 |

Call target counts did not change. The "after" column is tuned on the test set and is not independent evidence.

### Claimed evidence

The label says what resolving each site requires. An edge to the right target marked `syntactic`, where the label requires types, claims more than the tool did ("Correct target, overclaimed evidence" in the grading table). The counts above grade targets only.

| Input | Before | After | Sites |
| --- | --: | --: | --- |
| `scoped` | 2 | 1 | Rust e33, `MemorySource.read()` (`src/source.rs:25`), both times; TypeScript e26, `source.read()` (`src/source.ts:18`), before only |
| `name` | 0 | 0 | It marks everything `inferred`. |

e33 is correct by name lookup on a written type, but the label requires types and the resolver marks it `syntactic`. It is not fixed. An index that reports `scoped` edges as `syntactic` has this error.

## Pinned public repositories

The nine repositories are the ZEXP-11 pins in `repos.tsv`. They have no labels, so nothing here is precision or recall.

### Tree-sitter cost

Times are in milliseconds. "Parse", "parse + extract", "×6 threads" and "SHA-256" are medians of 5 runs; "parse" and "extract" are single-threaded. "Resolve" is one pass, not a median, of the `scoped` tier over the whole project. Peak RSS covers a benchmark process that also ran the `name` tier, which holds far more edges.

This run was made at a load average of 27 to 33 on 20 CPUs. Parse and extract times were 1.0 to 2.9 times those of the run committed at 8ceaac2, made at a load of 17 to 19, so read them as orders of magnitude.

| Repository | Files | Lines | Parse | Parse + extract | ×6 threads | Resolve | SHA-256 of all files | Reparse: incremental / full (median per file) | Files with parse errors | Peak RSS MiB |
| --- | --: | --: | --: | --: | --: | --: | --: | --- | --: | --: |
| cargo-codesign-rs (Rust) | 34 | 7,620 | 37 | 47 | 19 | 6 | 0.8 | 0.022 / 0.323 | 0 | 10 |
| tellus (Rust) | 160 | 98,334 | 423 | 530 | 180 | 245 | 7.4 | 0.033 / 0.843 | 2 | 770 |
| tokio (Rust) | 824 | 197,486 | 727 | 893 | 359 | 279 | 24.3 | 0.023 / 0.260 | 0 | 942 |
| vercel-error (TypeScript) | 42 | 5,640 | 20 | 48 | 25 | 4 | 0.4 | 0.023 / 0.258 | 0 | 9 |
| glm-acp-agent (TypeScript) | 83 | 39,878 | 351 | 312 | 114 | 45 | 6.1 | 0.030 / 1.043 | 0 | 50 |
| vue-core (TypeScript) | 493 | 172,897 | 635 | 639 | 271 | 182 | 16.0 | 0.025 / 0.309 | 2 | 612 |
| chibi-yomi (Python) | 27 | 3,129 | 18 | 22 | 16 | 2 | 0.3 | 0.093 / 0.346 | 0 | 9 |
| s7commplus (Python) | 174 | 63,408 | 209 | 279 | 92 | 82 | 5.6 | 0.077 / 0.437 | 0 | 79 |
| django (Python) | 2,942 | 533,905 | 1,951 | 2,430 | 608 | 821 | 50.3 | 0.021 / 0.083 | 0 | 1,982 |

The incremental test inserts one comment line in the middle of a file and reparses every file in the smaller repositories and an evenly spaced sample of 200 to 250 files in larger ones. Each incremental tree is compared with a fresh parse node by node (kind, byte range, positions and error flags), and none differed. It measures parsing only, not extraction or resolution. Medians and 95th percentiles follow protocol §4.8.

For EXP-PERF-002: hashing every file costs a small fraction of parsing it, so reusing facts keyed by content hash and parser version is cheap. The spike has no cache, so it does not show that unchanged files are skipped. Resolution runs over the whole project and is not incremental here.

### SCIP cost

One run each, in containers. Rust and TypeScript dependencies were fetched first; Python dependencies were not installed. All exited 0.

| Repository | Mode | Seconds | Peak RSS MiB | Index MB | Documents / source files |
| --- | --- | --: | --: | --: | --- |
| cargo-codesign-rs | rust | 4.2 | 941 | 1.1 | 33 / 34 |
| cargo-codesign-rs | rust-hardened | 1.8 | 907 | 1.1 | |
| tellus | rust | 25.5 | 3,419 | 19.5 | 158 / 162 |
| tellus | rust-hardened | 9.8 | 3,172 | 19.4 | |
| tokio | rust | 15.0 | 2,262 | 22.9 | 710 / 824 |
| tokio | rust-hardened | 12.0 | 2,143 | 22.8 | |
| vercel-error | typescript | 0.8 | 307 | 0.2 | 20 / 42 |
| glm-acp-agent | typescript | 2.9 | 540 | 9.2 | 83 / 83 |
| vue-core | typescript | 10.2 | 1,179 | 23.9 | 445 / 493 |
| chibi-yomi | python | 3.3 | 278 | 0.5 | 27 / 27 |
| s7commplus | python | 15.3 | 986 | 10.3 | 174 / 174 |
| django | python | 62.4 | 3,966 | 81.8 | 2,941 / 2,942 |

### Agreement at call sites

Every call site Tree-sitter found, joined to SCIP by file and start position. "Neither" is mostly calls into dependencies and the standard library. Code inside a Rust macro invocation is not parsed into call sites. The spike counts possible calls there, a name followed by a parenthesised group: tokio has 14,641, tellus 7,918 and cargo-codesign-rs 348. Not all are calls; `stringify!(f())` counts one and calls nothing.

| Repository | Call sites | Same target | Different | Tree-sitter only | SCIP only | Neither | Same, as a share of SCIP-resolved |
| --- | --: | --: | --: | --: | --: | --: | --: |
| cargo-codesign-rs | 3,244 | 414 | 1 | 126 | 46 | 2,657 | 90% |
| tellus | 38,404 | 9,906 | 12 | 181 | 5,441 | 22,864 | 64% |
| tokio | 49,431 | 4,753 | 20 | 1,354 | 11,694 | 31,610 | 29% |
| vercel-error | 2,118 | 93 | 1 | 406 | 6 | 1,612 | 93% |
| glm-acp-agent | 17,897 | 4,686 | 737 | 0 | 379 | 12,095 | 81% |
| vue-core | 65,115 | 9,975 | 1,347 | 79 | 13,102 | 40,612 | 41% |
| chibi-yomi | 1,721 | 244 | 0 | 99 | 21 | 1,357 | 92% |
| s7commplus | 21,199 | 8,817 | 0 | 5 | 1,006 | 11,371 | 90% |
| django | 193,794 | 63,191 | 5,459 | 1,642 | 12,783 | 110,719 | 78% |

Why the two differ, where it was checked:

- **django, different (5,459).** At 4,030 sites SCIP's target is `class DateTimeField` while the word at the site names another class defined in the same module, `django/db/models/fields/__init__.py`. Tree-sitter's target is the class the site spells at all 4,030. For example, the index labels `models.UUIDField` as `DateTimeField` (`tests/model_fields/test_uuid.py:81`), though it has a separate symbol for `UUIDField` elsewhere. The other 1,429 were not classified.
- **glm-acp-agent, different (737).** All are in the same file as the other tool's target. The five sampled were `new X()`: Tree-sitter names the class, SCIP the constructor.
- **vue-core, different (1,347).** All are in the same file as the other tool's target. The five sampled were overloads: each tool picks a different signature.
- **vercel-error, Tree-sitter only (406).** 337 are in `*.spec.ts` files, which the repository's `tsconfig.json` excludes, so SCIP never saw them.
- **tokio, Tree-sitter only (1,354).** rust-analyzer indexes one configuration. 857 of these sites are in files with a `cfg` attribute on a feature, `loom`, `tokio_unstable` or an OS. The check is per file, not per item, so it shows an association, not the cause at each site.
- **vue-core, SCIP only (13,102).** Tree-sitter reports 11,561 as `not_found`. The cause was not investigated.

The full reason counts are in `results/compare-*.json`. The classes above are counted by `classify.py`, which states each rule, and its output is `results/classification.txt`.

## Defects found by running on real repositories

The fixtures caught none of these.

1. **Stack overflow.** At eb917af the `scoped` resolver aborted with a stack overflow on `cargo-codesign-rs` and `tokio`, two of the nine. Glob imports that form a cycle recursed without end. Fixed by bounding the walk; two recursive AST walks are now loops, and files cut off by the depth limit of 400 are counted. An index built from untrusted source needs such bounds, and a test on hostile input, from the start.
2. **Rust namespaces.** `x.f()` resolved to a field named `f`, and `name!()` to a function named `name`. Fixed in 3c1fa85. Disagreements went from 479 to 12 on tellus and from 87 to 20 on tokio; fixture scores did not change.
3. **TypeScript object literals.** A method such as `render() {}` in an object literal was bound as a name in the enclosing scope, where it could hide an import, so `render()` resolved to it. All 286 of vue-core's disagreements across files were this. Disagreements went from 1,634 to 1,347 there, and four sites in glm-acp-agent that only Tree-sitter resolved are gone; fixture scores did not change.
4. **Multiline SCIP ranges.** The spike's reader read the end column of a range that spans lines on its first line. Such ranges occur in real indexes (above). Call-site counts did not change when they were skipped.
5. **scip-python wrong symbol**, described above.
6. **Windows**, described below.

## Project code execution (EXP-PRIV-001)

Each case is a synthetic repository holding one trap that writes a marker. Every producer run had no network. A control command first showed that the trap can fire. Linux aarch64 only; results in `results/probes-linux-arm64.tsv`.

### rust-analyzer

| Trap in the repository | Default `scip` | Config disables build scripts and proc macros | + environment overrides | + build-script override command |
| --- | --- | --- | --- | --- |
| `build.rs` | **ran** | **ran** | **ran** | did not run |
| procedural macro | **ran** | **ran** | **ran** | did not run |
| `.cargo/config.toml` `rustc-wrapper` | **ran** | **ran** | did not run | did not run |
| `rustc-workspace-wrapper` | **ran** | **ran** | did not run | did not run |
| `build.rustc` | **ran** | **ran** | did not run | did not run |
| `rust-toolchain.toml` with a `path` | **ran** | **ran** | did not run | did not run |

- The `scip` subcommand ignores `cargo.buildScripts.enable` and `procMacro.enable`. Reading `cli/scip.rs` at 93f48034d8 shows both settings fixed in code.
- The last column sets `cargo.buildScripts.overrideCommand=["true"]` and the environment variables `RUSTUP_TOOLCHAIN`, `RUSTC`, `RUSTC_WRAPPER` and `RUSTC_WORKSPACE_WRAPPER`. It stopped every trap tried. It is a deny list, so it does not prove that nothing else runs.
- A `rust-analyzer.toml` override command did not fire, but no control showed that it could. A relative toolchain path was an invalid trap. Both are **unknown**.

**What hardening loses.** On a synthetic crate, default SCIP + call sites resolved 3 of 3 calls and the hardened mode 1 of 3: it lost the item made by a procedural macro and the item behind a build-script `cfg`. On the pinned repositories the loss was small: 78 of 15,359 SCIP-resolved call sites on tellus, 9 of 16,467 on tokio and none on cargo-codesign-rs. A repository that generates much of its code would lose more.

### scip-typescript and scip-python

| Producer and mode | Result |
| --- | --- |
| scip-typescript, default | None ran: npm lifecycle scripts, a repository-local `typescript` package and compiler plugin, `yarnPath`, `.pnpmfile.cjs`. |
| scip-typescript `--yarn-workspaces` | **Ran** the repository's `yarnPath` script, from `.yarnrc` and from `.yarnrc.yml`. |
| scip-typescript `--pnpm-workspaces` | **Ran** `.pnpmfile.cjs`. |
| scip-typescript `--infer-tsconfig` | Ran nothing, but wrote `tsconfig.json` into the repository. |
| scip-python, default | None ran: import-time effects in `app.py`, `setup.py` and `conftest.py`; shadow `pip`, `json` and `sitecustomize` modules; a repository virtualenv and `.pth` file. It does start `python3`, `pip` and `git` from `PATH`. |

"Did not run" covers only the traps tried.

The dependency fetch used for the pinned repositories ran in a container with network access and install scripts disabled. It was not probed, and may run repository code.

### What this means for importing SCIP (recommendation)

- zexplore reads `.scip` files and never starts a producer.
- Whoever produces an index does so in a sandbox with no network, treating the producer as running the repository's code.
- zexplore treats an index as untrusted input. The spike's reader limits the size to 256 MiB, and accepts only relative paths that stay inside the snapshot. It checks that each occurrence range is on one line and inside that line. A range that spans lines is counted and not read: tokio's index has 710, tellus's 158, cargo-codesign-rs's 33 and django's 6. Enclosing ranges are counted but not read.
- The SCIP schema has no per-document digest, and the producers here embedded no document text. zexplore cannot tell which source an index was built from, so it must record that itself. Without it, [graph semantics](../design/graph-semantics.md) limits imported edges to `inferred`.
- Keep the producer's name and version on each imported edge. The spike's reader labels them `compiler_confirmed`, which holds for the fixture runs because the same script indexed the same files. The django result shows the label says who concluded, not that the conclusion is right.

## Failure behaviour

Synthetic projects, Linux aarch64 containers, no network (`results/producer-failures-linux-arm64.tsv`).

| Case | rust-analyzer | scip-typescript | scip-python |
| --- | --- | --- | --- |
| Syntax error in one file | exit 0 | exit 0 | exit 0 |
| Declared or imported dependency missing | exit 0; `cargo metadata` fails, a warning is logged and the dependency is left out | exit 0 | exit 0 |
| No manifest or project config | exit 1, no index | exit 1, no index | baseline has none; exit 0 |
| Empty directory | exit 1, no index | exit 1, no index | exit 0, an index with no documents |

A SCIP file has no overall length or document count. Cut between two documents it reads as a smaller index; cut inside one it is an error (a synthetic test in `extract/tests/resolve.rs`).

An exit status of 0 says nothing about completeness. Together with the coverage gaps above (`tsconfig.json` excludes, one `cfg` set), an importer has to compare the index's documents with the snapshot's files and report the rest as uncovered (EXP-COV-002).

For Tree-sitter, a broken file still yields its definitions and is flagged with its error count. The spike reports files over 2 MiB as skipped, and unresolved sites carry a reason.

## Native platform support

From CI run 51180339711 at 69a74d1 on pull request 5, standard hosted runners. Producers indexed the two-file synthetic projects.

| Target | Spike build and 19 tests | rust-analyzer | scip-typescript | scip-python |
| --- | --- | --- | --- | --- |
| Linux x86-64 | pass | 2 documents | 2 documents | 2 documents |
| Linux ARM64 | pass | 2 documents | 2 documents | 2 documents |
| macOS ARM64 | pass | 2 documents | 2 documents | 2 documents |
| Windows x86-64 | pass | exit 0, paths rejected | exit 0, paths rejected | crashes |

- **Windows paths.** Both wrote `src\a.rs` or `src\a.ts`. The SCIP schema (documented) requires `/` on every platform. The spike's reader rejects a backslash, so it kept no document from `src`. An importer could convert `\` to `/` before its path checks for an index known to come from Windows. That conversion is not tested.
- **scip-python on Windows** fails at startup with `Invalid regular expression: /\/g` in `PythonEnvironment.ts`: it builds a pattern from the path separator.
- Runner filesystems: case-sensitive on Linux, case-insensitive on macOS and Windows. Git on the Windows runner had `core.autocrlf=true`.

EXP-PLAT-001 asks for the offline fixture reader, which ZEXP-10 owns. This run shows only that the spike builds and behaves the same on four targets.

## What the index can rely on (recommendation)

| Requirement | Evidence here | Still open |
| --- | --- | --- |
| EXP-ACC-001, 002 | `scoped` picked the right one of two same-named definitions and ignored the labelled text matches. | Larger labelled sets; `tsconfig` path aliases. |
| EXP-ACC-003 | Edges carry their caller, which the SCIP join keeps. | No traversal was built. |
| EXP-ACC-004 | Every edge carries an evidence class. `scoped` marked one edge `syntactic` whose label requires types (Rust e33). | Fix that overclaim; the snapshot binding above. |
| EXP-ACC-006 | Every edge carries one evidence class. | The spike names the producer and version once per index, not on each edge. |
| EXP-COV-002 | Unresolved sites, parse errors and skipped files are all available. | Possible calls inside macro arguments are counted but not located. |
| EXP-PERF-002 | Hashing is cheap; incremental parsing matched fresh parsing. | No cache; resolution is whole-project. |
| EXP-PRIV-001 | Which producer modes run repository code. | Other platforms; the fetch step. |
| EXP-PRIV-004 | Reading a SCIP file runs nothing, and the build script and macro traps show why zexplore must not run a producer. | The spike records neither the snapshot nor the configuration of an import, so none of its imports may confirm an edge. |

Recommendation: build on Tree-sitter with scoped resolution, and abstain when more than one target remains. Treat SCIP as an optional import that adds typed method calls, which matters most where Tree-sitter's share was lowest (tokio, vue-core, tellus). Do not let either silently replace the other where they disagree.

## Rubric (EXP-EVAL-003)

The decision is which inputs to index. Each option is scored against the [comparison rubric](../milestones.md#comparison-rubric). **O** is observed, **D** documented, **R** read from source and **U** unknown.

| Criterion | `name` | `scoped` | SCIP alone | SCIP + call sites |
| --- | --- | --- | --- | --- |
| Correctness, fixture calls ([other kinds](#fixtures-precision-and-recall)) | 38 of 44 found, 32 wrong (O) | 38 of 44, 0 wrong; 1 overclaim (O) | No call edges. References 74 of 75, 1 wrong (O) | 42 of 44, 0 wrong (O) |
| Disclosure | Lists unresolved sites; every edge `inferred` (O) | Lists unresolved sites with a reason; `syntactic` or `inferred` (O). Possible calls in macro arguments are counted, not located | Lists nothing it missed; one class on every edge (R) | Same as SCIP alone: the join drops the unresolved list (R) |
| Offline use | Yes (O) | Yes (O) | Reading: yes (O). Producing: yes, with no key, once Rust and TypeScript dependencies are fetched (O) | As SCIP alone |
| Execution of repository code | No (R) | No (R) | Reading: no (R). Producing: rust-analyzer does by default; the other two default modes ran none of the traps (O) | As SCIP alone |
| Updates: a one-file edit | Reparse is 0.02 to 0.09 ms median per file and equals a fresh parse (O). Resolution reruns over the project, 2 to 3,178 ms, one pass per repository (O). Equality of an updated index: U | Reparse as `name`; resolution 2 to 821 ms, one pass per repository (O). Equality: U | Only full runs were measured, 0.8 to 62 s (O). Reuse and equality: U | As SCIP alone, plus the Tree-sitter costs |
| Failure: interrupted write or a concurrent writer | U: no index is stored. A broken source file is flagged and keeps its definitions (O) | As `name` | A file cut between two documents reads as a smaller index without error (O, synthetic). What a killed producer leaves: U | As SCIP alone |
| Platforms | Built and tested on all four targets (O) | As `name` | Reader on all four (O). Producers: three targets indexed; on Windows two wrote rejected paths and scip-python crashed (O) | As SCIP alone |
| Terms | MIT (D). The licence text does not restrict publishing results (R) | As `name` | Apache-2.0 reader and scip-typescript, MIT scip-python, MIT or Apache-2.0 rust-analyzer (D). Producers' own dependencies: U | As SCIP alone |

Choice and reason: the recommendation above. Offline use was checked by `probes/offline.sh`, which re-scores all five fixtures, reading their indexes, in a container with only loopback; all five outputs equal `results/after/` (Linux ARM64).

## Limitations

- The fixtures are small, and the "after" numbers are tuned on them.
- `scoped` still marks one edge `syntactic` that needs types (Rust e33).
- These scores are not EXP-ACC-005 results. Its floors are set before the scored run, and nothing here sets them.
- Query completeness, `implements` and `overrides` were not scored.
- TypeScript `tsconfig` path aliases and package-name imports are not handled.
- A Rust `let` later in a block can shadow an earlier call of the same name.
- When one scope declares a name twice, such as under Python `if`/`else` or two Rust `#[cfg]` items, the later declaration replaces the earlier one and calls get one `syntactic` edge to it, where there should be none. Observed on a two-file synthetic project (EXP-ACC-006). How many edges this affects in the measured repositories was not counted.
- Disagreement causes rest on small samples where stated.
- Timings are from a loaded shared machine; SCIP costs are single runs.
- Execution and failure probes ran on Linux aarch64 only.
