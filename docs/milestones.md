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
| ZE-M0 · Baseline | Pin repositories and questions. Capture Claude Code and Codex baselines. Compare Tree-sitter, SCIP and SpannerCG, then record the indexing and storage choices. [EXP-PLAT-001](requirements.md#exp-plat-001) |
| ZE-M1 · Local explorer | Index Rust, TypeScript and Python fixtures offline. Find definitions, references and literal matches in JSON. Reopen the index and update only affected entries after an edit. [EXP-PLAT-002](requirements.md#exp-plat-002) [EXP-PLAT-003](requirements.md#exp-plat-003) [EXP-PLAT-004](requirements.md#exp-plat-004) |
| ZE-M2 · Graph and MCP | Trace callers, dependencies, likely impact and relevant tests. Compare CLI and stdio MCP evidence in both existing agents. Include partial and empty results, confidence and compiler-derived data where available. First standalone candidate. [EXP-PLAT-005](requirements.md#exp-plat-005) |
| ZE-M3 · Intelligent exploration | Answer an open question with bounded local or lower-cost inference. Return citations and flag insufficient evidence. Compare frontier context and task success with ZE-M0. |
| ZE-M4 · Shared indexes | Query authorized repositories across languages, adding Swift, Dart and Kotlin. Demonstrate background refresh and cache reuse. Edits and deletions in one worktree must leave the other view intact. |
| ZE-M5 · Context optimization | Compare adaptive context budgets, caching, duplicate suppression and task-specific context against the baselines. Report cost per successful task and quality. |

These are planned acceptance criteria. Link implementation work to its milestone and [requirement IDs](requirements.md). Record the result in the [verification matrix](verification-matrix.md) before claiming support.
