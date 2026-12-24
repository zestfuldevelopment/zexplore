# Initiative ZE — zexplore

**Outcome.** Give agents accurate, low-cost repository context through a standalone CLI and MCP server.

**Scope**

- **Repository understanding** — Discovery, parsing, snapshots and incremental indexing
- **Code intelligence** — Symbols, references, dependencies and call graphs
- **Deterministic retrieval** — Search, traversal, ranking and context selection
- **AI-assisted exploration** — Investigation planning, lower-cost models and local inference
- **Agent integration** — CLI, MCP, structured results and evidence
- **Shared intelligence** — Cross-repository queries, caches and private worktree overlays
- **Evaluation** — Accuracy, latency, cost and token consumption

| Milestone | Demonstration required |
| --- | --- |
| ZE-M0 · Baseline | Pin repositories and questions. Freeze the protocol and answer key. Capture Claude Code and Codex baselines in approved stages. Measure Tree-sitter, SCIP and CodeGraph, compare SpannerCG from source and documentation, then record the indexing and storage choices. |
| ZE-M1 · Local explorer | Index Rust, TypeScript and Python fixtures offline. Find definitions, references and literal matches in JSON. Reopen the index and update only affected entries after an edit, including edits that are not committed. |
| ZE-M2 · Graph and MCP | Trace callers, dependencies, likely impact and relevant tests. Compare CLI and stdio MCP evidence in both existing agents. Include partial and empty results, confidence and compiler-derived data where available. Answer a call graph query offline with no API key. First standalone candidate. |
| ZE-M3 · Intelligent exploration | Answer an open question with bounded local or lower-cost inference. Return citations and flag insufficient evidence. Compare frontier input tokens and task success with a baseline rerun beside it, as the [protocol](evaluation/protocol.md#5-pinned-conditions) requires. |
| ZE-M4 · Shared indexes | Query authorized repositories across languages, adding Swift, Dart and Kotlin. Demonstrate background refresh and cache reuse. Edits and deletions in one worktree must leave the other view intact. |
| ZE-M5 · Context optimization | Compare adaptive context budgets, caching, duplicate suppression and task-specific context against the baselines. Report cost per successful task and quality. |

## Evidence for each milestone

A milestone is complete when every gate below has reviewed evidence. Passing the matrix rows alone is not enough. A gate that cannot be met is recorded as Blocked with its cause, and the milestone stays open until the project owner decides.

| Milestone | Gate | Requirements |
| --- | --- | --- |
| ZE-M0 | The corpus rebuilds and the offline reader passes on all four hosts. A pilot on one host does not satisfy this. | [COV-001](requirements.md#exp-cov-001), [PLAT-001](requirements.md#exp-plat-001) |
| ZE-M0 | The protocol and answer key are frozen before the runs they judge. | [EVAL-001](requirements.md#exp-eval-001) |
| ZE-M0 | Usage accounting reproduces a known example, including unknowns. | [COST-001](requirements.md#exp-cost-001) |
| ZE-M0 | Both agent baselines are published. **Only the screen and pilot are approved**, within the [protocol's limits](evaluation/protocol.md#10-staged-plan). The 288-run baseline needs a further decision by the project owner. | [EVAL-002](requirements.md#exp-eval-002) |
| ZE-M0 | Decision records for index inputs, graph tools and storage meet the rubric below. | [EVAL-003](requirements.md#exp-eval-003) |
| ZE-M1 | Definitions, references and literal matches are correct, cited and scored in all three languages, offline. | [ACC-001](requirements.md#exp-acc-001), [002](requirements.md#exp-acc-002), [005](requirements.md#exp-acc-005), [006](requirements.md#exp-acc-006), [EVD-001](requirements.md#exp-evd-001), [DET-001](requirements.md#exp-det-001), [PRIV-001](requirements.md#exp-priv-001) |
| ZE-M1 | Answers follow edits and name the snapshot they describe. | [FRESH-001](requirements.md#exp-fresh-001), [002](requirements.md#exp-fresh-002), [004](requirements.md#exp-fresh-004), [005](requirements.md#exp-fresh-005) |
| ZE-M1 | The index survives interruption, versions leave each other's indexes alone and show when they use one, and speed is published for the declared reference. | [RES-001](requirements.md#exp-res-001), [006](requirements.md#exp-res-006), [008](requirements.md#exp-res-008), [PERF-001](requirements.md#exp-perf-001), [002](requirements.md#exp-perf-002) |
| ZE-M1 | All of the above pass on the four hosts. | [PLAT-002](requirements.md#exp-plat-002), [003](requirements.md#exp-plat-003), [004](requirements.md#exp-plat-004) |
| ZE-M2 | Callers, dependencies, impact, tests and paths are correct, with their evidence class and completeness. Calls are scored. | [ACC-003](requirements.md#exp-acc-003), [004](requirements.md#exp-acc-004), [005](requirements.md#exp-acc-005), [007](requirements.md#exp-acc-007), [COV-002](requirements.md#exp-cov-002), [003](requirements.md#exp-cov-003), [004](requirements.md#exp-cov-004), [DET-002](requirements.md#exp-det-002) |
| ZE-M2 | The CLI and MCP give the same evidence in both agents, on the four hosts. | [EVD-002](requirements.md#exp-evd-002), [API-001](requirements.md#exp-api-001), [002](requirements.md#exp-api-002), [RES-002](requirements.md#exp-res-002), [004](requirements.md#exp-res-004), [PLAT-005](requirements.md#exp-plat-005) |
| ZE-M2 | Scope, settings, logs, compiler data, fallback, index cleanup and read-only use behave as specified. | [RES-007](requirements.md#exp-res-007), [ISO-001](requirements.md#exp-iso-001), [CFG-001](requirements.md#exp-cfg-001), [002](requirements.md#exp-cfg-002), [003](requirements.md#exp-cfg-003), [004](requirements.md#exp-cfg-004), [PRIV-003](requirements.md#exp-priv-003), [004](requirements.md#exp-priv-004), [FRESH-006](requirements.md#exp-fresh-006), [007](requirements.md#exp-fresh-007), [PLAT-006](requirements.md#exp-plat-006) |
| ZE-M2 | Every released artifact can be rebuilt from public source, with the differences listed. | [REL-001](requirements.md#exp-rel-001) |
| ZE-M3 | Cited answers stay inside every limit and approved destination. | [EVD-003](requirements.md#exp-evd-003), [COST-002](requirements.md#exp-cost-002), [003](requirements.md#exp-cost-003), [005](requirements.md#exp-cost-005), [006](requirements.md#exp-cost-006), [PRIV-002](requirements.md#exp-priv-002), [005](requirements.md#exp-priv-005), [RES-003](requirements.md#exp-res-003) |
| ZE-M4 | Shared indexes keep worktrees, permissions and repositories apart. | [FRESH-003](requirements.md#exp-fresh-003), [ISO-002](requirements.md#exp-iso-002), [003](requirements.md#exp-iso-003) |
| ZE-M4 | Swift, Dart and Kotlin coverage, and background refresh. | **No ID yet** |
| ZE-M5 | Timing and the token hypothesis are published by the protocol's verdict rules. | [PERF-003](requirements.md#exp-perf-003), [COST-004](requirements.md#exp-cost-004) |
| ZE-M5 | Adaptive budgets, duplicate suppression and task-specific context are compared with the baselines. | **No ID yet** |

Gates marked **No ID yet** need requirements, approved by the project owner, before work on that milestone starts. Writing them now would guess at designs that ZE-M2 and ZE-M3 will inform.

ZE-M2 is the milestone that meets the shared Zestful Agents baseline INT-001: an offline call graph query with no API key. ZE-M1 finds definitions, references and literal matches offline, but has no call graph.

### Comparison rubric

Each ZE-M0 decision record scores every option on these criteria (EXP-EVAL-003). Mark each result as observed, documented, read from source or unknown.

| Criterion | Question |
| --- | --- |
| Correctness | What are precision and recall on the labelled fixtures, by language and edge kind? |
| Disclosure | Does the answer show what it missed, and separate certain from possible edges? |
| Offline use | Does it work with no network, account or key? |
| Execution | Does it run code from the repository? |
| Updates | What does a one-file edit cost, and does the result equal a clean build? |
| Failure | What does a reader see after an interrupted write, or beside a writer? |
| Platforms | Which of the four native targets were run? |
| Terms | Do the licence and terms allow use, and publishing results? |

An option that cannot be run is **Blocked** with its cause. Unknown is not a failing score, and it is not evidence for another option.

These are planned acceptance criteria. Link implementation work to its milestone and [requirement IDs](requirements.md). Record the result in the [verification matrix](verification-matrix.md) before claiming support.
