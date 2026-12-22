# SpannerCG and CodeGraph

[Architecture](../architecture.md) · [Requirements](../requirements.md) · [Verification matrix](../verification-matrix.md) · [Evaluation protocol](protocol.md)

What the two existing code-graph tools do, where they fall short of the EXP requirements, and whether zexplore should reuse them, compare against them or differ from them. Work item ZEXP-12, written 2026-12-22. Every requirement stays **Pending**: nothing here verifies zexplore, and no agent or model was run.

## Recommendation

**Status:** The recommendation not to build zexplore on CodeGraph or SpannerCG was accepted by the project owner on 2026-12-22. This is a decision and not a test result.

| Tool | Reuse | Compare against | Differ on |
| --- | --- | --- | --- |
| CodeGraph 1.6.7 | Do not adopt it as zexplore's engine. Borrow ideas: one bounded call that returns source and call paths, stored unresolved references, a stale-file notice on answers. | Yes. It is the runnable graph arm (`CC-G`). | Snapshot identity, a completeness state on every answer, atomic publication, visible evidence class, no resolution by name alone. |
| SpannerCG 0.1.19 | Do not adopt it. Its SCIP overlay, and its default check against publishing without SCIP over a graph that has it, are worth studying. | On paper only. The project owner decided on 2026-12-22 to compare without running it. | A local store with no server, no dependency whose terms restrict publishing measurements, and evidence classes that reach the caller. |

The gap zexplore can fill is not "a code graph". CodeGraph already builds one locally, quickly and offline. The gap is an answer that says **which snapshot it describes, how each edge was established and what it could not see**. CodeGraph 1.6.7 did not do this in our probes, and on a partly built index it returned "no callers" as if that were a fact.

## Marks

| Mark | Meaning |
| --- | --- |
| **O** | Observed here, by running the tool. Commands are under [Repeating this](#repeating-this). |
| **D** | Documented by the vendor. Not checked. |
| **S** | Read from the source. Not run. A reading of code, not a measurement. |
| **?** | Unknown. |

SpannerCG was never executed, so no SpannerCG claim is marked **O**.

## What was examined

| | CodeGraph | SpannerCG |
| --- | --- | --- |
| Repository | [colbymchenry/codegraph](https://github.com/colbymchenry/codegraph) | [cloudspannerecosystem/spannercg](https://github.com/cloudspannerecosystem/spannercg) |
| Package | `@colbymchenry/codegraph@1.6.7` | `@google-cloud/spannercg@0.1.19` |
| Licence of the tool | MIT | MIT |
| Source read | commit `6b9839fe`, 109 commits after tag `v1.6.7` (`1dd70eb2`). The README and benchmark files cited below are unchanged since the tag. | commit `0be8aa41994daa80a3f2262bed4c6ff12dc4494b` |
| Storage | SQLite in `.codegraph/` (**O**) | Local SQLite, published to Cloud Spanner or Spanner Omni (**S**, **D**) |
| Lineage | | Derived from CodeGraph. Its README says so and its licence carries both copyrights (**D**). |

Host for every observation: Linux aarch64, Ubuntu 24.04.5, kernel 7.0.0-1027-nvidia, 20 cores, 121 GB RAM, ext4, Docker 29.6.2. Probes ran in a `node:24-bookworm-slim` container (Node 24.24.0) with `--network none --cpus 4 --memory 16g`. The host was shared and loaded (load average 4 to 36), so timings are indicative.

## Where an existing tool already meets a requirement

Stated plainly, because zexplore should not claim these as its advantage. "Meets" means CodeGraph behaved as the requirement asks in these probes, not that the requirement is verified for any product.

- **EXP-PRIV-001.** Offline, no credentials, and no repository code ran: the fixture's `build.rs` and `postinstall` markers were not created (**O**).
- **EXP-DET-001.** Identical graph dump, `explore` and `callers` output from two absolute roots, and on a repeated query (**O**).
- **EXP-DET-002.** After a rename, deletions and an added file, the incrementally updated graph equalled a clean build. Small fixture only (**O**).
- **EXP-PERF-001.** A warm MCP `explore` had a median of 23.3 ms and p95 of 32.2 ms over 50 queries on ripgrep 14.1.1, against a 100 ms target (**O**). Every reply was checked for errors and had to include the queried function's source line. zexplore has not declared its reference corpus, so this is one repository on one host.
- **EXP-ACC-001**, on the probe fixture: same-named definitions in different modules were kept apart and reported as ambiguous, and `--file` narrowed them (**O**).

## Requirement map

| Requirement | CodeGraph | SpannerCG |
| --- | --- | --- |
| EXP-ACC-001 qualified definitions | Met on the probe fixture (**O**). Selected snapshot: none. | Same node model expected from the lineage (**?**). |
| EXP-ACC-002 reference or text match | Comments were not reported; function values are `references` (**O**). A Python local that hides a name is reported as a call (**O**). | Name matching without SCIP (**D**). |
| EXP-ACC-003 direction and depth | `callers`, `callees`, `impact --depth`. At depth 3 `impact` returned 16 of 19 expected symbols with no depth per result (**O**). | `callers`, `callees`, `impact` commands exist (**S**). |
| EXP-ACC-004 inferred edges labelled | Stored as `provenance: "heuristic"` and present in JSON `edges`; the flat `callers` list drops it (**O**). | `provenance` records `scip` or `heuristic`, but the SCIP adapter says traversal and `explore` never branch on `scip` (**S**). |
| EXP-COV-002 skipped, failed, unresolved | Unresolved references are stored but not shown by `callers`, `node` or `explore`. A Haskell file was omitted with `unparsedLanguages: []`, and a syntax error counted as 0 parse errors (**O**). | Unresolved rows are stored and published; we found no tool output that lists them (**S**). |
| EXP-COV-003 empty, unknown, truncated | `truncated` is set for `--limit`. No completeness field. "Not found" is plain text with exit 0, even with `-j` (**O**). | **?** |
| EXP-FRESH-001 stale edges removed | Renamed definitions disappeared after `sync` (**O**). | `sync` pushes changed and removed files (**S**, **D**). |
| EXP-FRESH-002 revision on every result | No. No revision, snapshot ID or content digest (**O**). | The indexed commit is written at publication; we found nothing in `src/` that reads it back (**S**). |
| EXP-FRESH-003 worktree view | A watcher syncs edits and banners pending files. `explore` re-reads source from disk, so one answer can mix generations (**O**). | A shared graph reflects what was last published; the source provider marks files `drifted` (**S**). |
| EXP-EVD-001 cited interval in snapshot | Paths and start lines; `explore` returns numbered source. No recorded snapshot to resolve against (**O**). | **S**: as above, with source bodies stored only when configured. |
| EXP-EVD-002 same across CLI and MCP | MCP exposes only `codegraph_explore` by default, whose text equalled CLI `explore` (**O**). The JSON that the CLI returns was not available over MCP. `CODEGRAPH_MCP_TOOLS` enables more tools (**S**), not tried. | MCP exposes only `spannercg_explore` by default; an environment variable enables the others (**S**). |
| EXP-ISO-001 permitted paths only | Symlinks leaving the root are indexed under in-repository paths; names and signatures are returned, the outside body is refused (**O**). | A realpath check guards reads; the walker follows symlinks (**S**). Behaviour **?**. |
| EXP-ISO-003 authorization per repository | MCP `projectPath` returned source from another indexed directory with no further check (**O**). | `--repo` and `projectPath` reach other repositories; access on Cloud Spanner is by IAM role (**S**, **D**). |
| EXP-PERF-002 reuse unchanged inputs | No-op `sync` median 216.9 ms (**O**). What it reuses: **?**. | Push diffs content hashes and sends changed files (**S**). |
| EXP-PRIV-001 offline, no credentials | Met (**O**). | With no backend configured, `index` skips the push and queries read local SQLite (**S**). Whether that works end to end: **?**. |
| EXP-PRIV-002 approved destinations | Telemetry is **on by default** on a clean home; `CODEGRAPH_TELEMETRY=0` turned it off (**O**). | Publishes the graph, and optionally source, to the configured database (**S**). Spanner client metrics are disabled and the update check honours `DO_NOT_TRACK` (**S**). |
| EXP-RES-001 atomic generation | **No** (**O**). See below. | The push deletes changed files' rows, then writes them back in slabs; we found no generation switch (**S**). What a reader sees meanwhile: **?**. |
| EXP-PLAT-002 identity and aliases | Spaces and Unicode paths were fine; aliases leaving scope are followed (**O**). Case and normalisation collisions: **?**. | **?** |
| EXP-PLAT-003 LF and CRLF | Correct lines on a CRLF file with multibyte text (**O**). | **?** |
| EXP-PLAT-004 interrupted replacement | **No** (**O**). See below. | **?** |
| Platforms | Linux arm64 ran (**O**). macOS and Windows builds (**D**). | Linux x86_64 and macOS with Omni (**D**). Linux arm64 and Windows: **?**. The registry lists an arm64 Omni image, which we have not run. |

## CodeGraph in detail

### Shared fixtures

The [ZE-M0 fixtures](../../corpus/fixtures) at `28f1821`, scored by [`score.mjs`](../../spikes/spannercg-codegraph/codegraph/score.mjs), matching symbols by position as [graph semantics](../design/graph-semantics.md) requires. Full output with a sample JSON answer: [`shared-fixtures.txt`](../../spikes/spannercg-codegraph/results/codegraph/shared-fixtures.txt) (**O**).

| Fixture | Certain call edges found | Cold index, one run | Index size |
| --- | --- | --- | --- |
| python-renamed-value | 1 of 1 | 572 ms | 217,088 bytes |
| python-similar-names | 10 of 13 | 412 ms | 241,664 bytes |
| python-unknown-empty | 1 of 1 | 427 ms | 217,088 bytes |
| rust-similar-names | 13 of 17 | 461 ms | 245,760 bytes |
| typescript-similar-names | 12 of 12 | 458 ms | 241,664 bytes |

Of the 7 certain call edges not found as `calls`:

- 2 are Python decorator applications, which CodeGraph stores as `decorates` edges. This is a difference of representation.
- 1 needs a receiver type (`MemorySource().read`).
- 3 are Rust macro work: a call inside a `macro_rules!` body, the macro invocation and a call to the generated function.
- 1 is a plain call through a `pub use` alias, which needs only syntax. `callers` then misses `migrate` with no sign that anything is missing.

For the 17 depth-1 caller queries:

| Measure | Result |
| --- | --- |
| Certain callers returned | 16 of 18 |
| Possible callers returned (dynamic or dispatched) | 0 of 13 |
| Callers returned that the label does not expect | 3: one false (a Python local), two are an interface or trait method reported as calling its implementation |
| Queries whose correct answer is "partial" | 10, and the answer has no way to say so |

The dynamic calls are the main risk for an agent: an answer listing only the certain callers looks complete.

### Wrong answers on the probe fixture

Labels were written before the tool ran ([`expected.md`](../../spikes/spannercg-codegraph/expected.md)) (**O**).

- `parse_config = len` followed by `parse_config("c")` is reported as a call to `config.parse_config`, with confidence 0.9. The Rust equivalent is handled correctly.
- After renaming `config.parse_config`, two calls that now point at nothing were bound to `legacy.parse_config`, a different function, as `calls` by `exact-match` with confidence 0.4. A clean build does the same, so this is the resolution rule and not stale data. The confidence appears in the JSON `edges` array, not in the `callers` list.
- The server's MCP instructions tell the agent to trust its results and not to re-check them with `grep`.

### Rebuild and publication

On ripgrep 14.1.1 (213 tracked files, 105 of them indexed; 3,791 nodes, 16,696 edges) (**O**), recorded in [`ripgrep-atomicity.txt`](../../spikes/spannercg-codegraph/results/codegraph/ripgrep-atomicity.txt):

- A full rebuild alone succeeded 10 of 10 times.
- With `callers` running repeatedly, 1 of 10 rebuilds exited 1 with `database is locked` and left an **empty index**. An earlier unrecorded run saw 2 of 10.
- During those rebuilds, 56 of 182 answers were `total: 0, truncated: false`. The warning went to stderr only.
- After `SIGKILL` at 100, 200, 400 or 600 ms into a rebuild, with no other process, the next query answered "not found" or `total: 0` with exit 0 and **no warning on either stream**. At 800 and 1000 ms the answer was right although about half the edges were missing. `status --strict` exited 1 each time and `sync` repaired the index.
- Incremental `sync` interrupted part way: not tested.

This fails EXP-RES-001, EXP-COV-003 and EXP-PLAT-004, and it is the strongest reason for zexplore to differ.

### Timings and size

ripgrep 14.1.1, from [`ripgrep-measure.txt`](../../spikes/spannercg-codegraph/results/codegraph/ripgrep-measure.txt) (**O**).

| Operation | Samples | Median | p95 |
| --- | --- | --- | --- |
| Cold index | 5 | 1,560.4 ms | 1,726.2 ms |
| `sync` with no changes | 10 | 216.9 ms | 243.2 ms |
| CLI `callers`, new process | 30 | 74.3 ms | 90.5 ms |
| CLI `explore`, new process | 30 | 267.0 ms | 304.2 ms |
| MCP `explore`, warm server | 50 | 23.3 ms | 32.2 ms |

The run fails unless each CLI `callers` sample returns a caller and each `explore` reply includes the source line of `search_parallel`. A reply to an unrelated query also names that symbol and its file, so names alone are not checked. All 53 MCP replies passed. The load average was 22 when this run started. Across runs the same day, cold-index medians ranged from 1.36 to 2.16 s and `sync` medians from 204 to 280 ms, so treat these as indicative.

The index was 15,028,224 bytes.

## SpannerCG in detail

### Why it was not run

The [Spanner Omni License Terms](https://cloud.google.com/terms/spanner-omni-license-terms), last modified April 22, 2026, say in section 3.4:

> **Benchmarking.** You may conduct benchmark tests of the Software (each a "Test"). You may not disclose the results of such Tests publicly or to any third party unless you (a) obtain Google's prior written consent, (b) provide Google all necessary information to replicate the Tests, and (c) allow Google to conduct benchmark tests of your publicly available products or services and publicly disclose the results of such tests.

The section goes on to restrict testing on behalf of a hyperscale cloud provider. Three related facts, without a view on how they combine:

- The same page opens by saying the terms apply only to Spanner Omni "obtained via third-party marketplaces or repositories". We have not established which terms cover the image in Google's own registry.
- The [Google Cloud Service Specific Terms](https://cloud.google.com/terms/service-terms) (page date December 20, 2026) have a benchmarking clause with different conditions, and list Spanner Omni as premium software.
- This repository is public.

The project owner decided to compare without running it. No Spanner Omni image was run, and the protocol lists the `CC-S` arm as Blocked. One image pull was started during this work and interrupted; no image or container was stored.

### What source and documentation show

- **Pipeline.** Extraction and resolution run locally into SQLite; publication copies the finished graph to Spanner (**S**).
- **Compiler evidence.** `index --scip` imports a SCIP index built by the user's CI. For covered files it replaces name matching; other files keep the heuristic path, in the same edge set (**S**, **D**). This is closer to `compiler_confirmed` than anything in CodeGraph, but the caller cannot tell the two apart from the query tools we read.
- **Downgrade check.** By default, a publishing run that applied no SCIP index is refused when the shared graph has at least one SCIP-covered file (**S**). It is a check on the whole run and does not guarantee coverage per file (**S**):
  - any SCIP index satisfies it, and we found no comparison of which files it covers with what was covered before;
  - `--no-scip-guard` turns it off for that run;
  - if the coverage probe itself fails, publication goes ahead.

  So compiler-resolved edges can still be replaced by name-matched ones. We read this from `src/db/scip-guard.ts`, `src/index.ts` and `src/bin/codegraph.ts` and did not try it.
- **Sharing.** One Spanner instance holds many repositories, with a registry that lets an agent query a repository it has not checked out (**D**, **S**). zexplore has no equivalent before ZE-M4.
- **Cost of running it.** A Cloud Spanner Enterprise instance autoscaling from 1 to 3 nodes, or a local Spanner Omni container with host networking, for which the README suggests 4 CPUs and 16 GB (**D**).
- **Telemetry.** Source comments mention usage telemetry, but we found no module that sends it, in the source or the published package (**S**).
- **A local mode may exist.** Because publication is skipped when no backend is configured (**S**), indexing and querying may work without any Spanner product. We did not try it: the decision was not to run SpannerCG.

## The 62% token claim

CodeGraph's README reports "88% fewer tool calls · 53% faster · 62% fewer tokens · 44% cheaper" (**D**).

**Method** (**D**, and **S** from `scripts/agent-eval/`):

- Seven public repositories, one broad architecture question each, four runs per arm, median per repository.
- Claude Opus 4.8, headless, with CodeGraph over MCP against an empty MCP configuration. Read, Grep and Bash in both arms. The CodeGraph CLI is blocked in both, after control runs were found using it through Bash in 26 of 28 cases.
- Tokens are summed over assistant turns: input, cache reads, cache creation and **output**.
- Re-measured 2026-08-05 on the then-current build. `package.json` at the commit that published the table says 1.5.0, not the 1.6.7 examined here.

**What can be checked without running agents.** The published per-repository token medians give savings of 77, 84, 41, 65, 53, 52 and 59%. Their mean is 61.5%, which matches the 62% headline. Their median is 59%, and the pooled saving (sum of one arm against the other) is 68%.

**What cannot be reproduced.**

- Repositories are cloned with `--depth 1` and **not pinned** to revisions.
- Raw run logs are written under `/tmp` and are not published.
- The harness measures tokens, time, cost, tool calls and resident context. We found **no grading of whether answers are correct**.
- Rerunning needs paid or subscription model runs, which were not allowed before the protocol merged and were not attempted. So the numbers are **not reproduced**.

**How it compares with EXP-COST-004.** The 62% is not evidence that the 50% hypothesis holds:

- It covers broad questions only, the kind most favourable to a graph tool. The protocol also has lookup, cross-file, ambiguous and absent questions.
- It has no quality margin.
- It counts output tokens, which the protocol's frontier input tokens leave out, and uses a different summary across repositories.
- The questions come from the project's own evaluation harness, so the tool may have been tuned on them (an inference, not something we checked).

The vendor also reports about 80% **more** retrieval context resident at the end of a three-turn session with CodeGraph than without (Claude Sonnet, a different campaign) (**D**). Its authors publish that against their own headline, which is to their credit and supports the protocol's resident-context metric.

## What zexplore should do

1. **Keep CodeGraph as the graph baseline** and pin 1.6.7 in the arm manifest, with telemetry off and its CLI hidden from other arms.
2. **Do not build on either engine.** Both lack the snapshot and completeness model the requirements start from. CodeGraph is TypeScript; whether its Rust parsing kernel is usable as a library was not assessed.
3. **Make these the visible differences**, each with a fixture: a snapshot ID on every result; `complete` or `partial` with the blocking sites; publication that a reader never sees half done; evidence class and producer on every edge; no edge from a matching name alone.
4. **Add the CodeGraph failures to zexplore's tests**: the hidden Python local, the rename that rebinds to another module, the alias call, the killed rebuild and the symlink leaving the root.
5. **Take from SpannerCG the idea of SCIP as an overlay** on syntactic edges, keeping the producer visible. ZEXP-13 owns that evaluation.

## Challenges to the ticket

- The ticket asked to run SpannerCG against Spanner Omni. The licence question should come first; it now has, and the ticket should drop that step.
- "62% fewer tokens, above our 50% hypothesis" compares different measures, as above.
- The ticket treats CodeGraph and SpannerCG as two tools. For graph quality they are related code at different ages, so SpannerCG should not be assumed to behave like 1.6.7, or unlike it.

## Repeating this

[`spikes/spannercg-codegraph/`](../../spikes/spannercg-codegraph/) holds the fixture, scripts, recorded output and the exact install, run and reproduction commands. It installs CodeGraph into a scratch prefix with telemetry off and never runs `codegraph install`, which edits agent configuration.

SpannerCG's source can be read with:

```sh
git clone https://github.com/cloudspannerecosystem/spannercg
git -C spannercg checkout 0be8aa41994daa80a3f2262bed4c6ff12dc4494b
```

The main files behind the **S** claims are `src/db/spanner-push.ts`, `src/extraction/scip-adapter.ts`, `src/db/scip-guard.ts`, `src/mcp/tools.ts`, `src/mcp/source-provider.ts`, `src/db/spanner-client.ts` and `src/bin/codegraph.ts`.

## Limits

- One host, one architecture, small fixtures and one repository with 105 indexed files. No large repository, no macOS or Windows.
- The shared fixtures were written by this project, and each tool result is from one run.
- The scorer matches a tool definition to a label by file, name and declaration span, and a call edge by source, target, file and line, not column. It does not score `references`, `imports` or `definitions` queries.
- Source reading covered the paths behind the claims above, not either whole code base.
- CodeGraph moves quickly. These results hold for 1.6.7.
