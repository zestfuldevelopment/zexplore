# zexplore architecture

**Proposed design** · [Requirements](requirements.md) · [Verification](verification-matrix.md) · [Milestones](milestones.md)

## From a query to evidence

The Rust CLI and stdio MCP server call the same query engine. A local index maps definitions, references and call edges to an identified snapshot. Structural answers require no model. For open-ended questions, an explicitly enabled investigator can choose further reads within the parent budget.

For example, a query about the callers of a parser can return two resolved edges and one unresolved dynamic call. A client can show the two citations immediately and label the result incomplete. If the file changes while the query runs, citations still refer to the generation that answered the query.

## zexplore request and result contract

The CLI and MCP tool call the same implementation. The host binds a permitted workspace to a revision or immutable snapshot. Scope can only narrow that selection. A caller can request smaller limits than the host allows.

```json
{
  "version": 1,
  "question": "Where is pane activity tracked?",
  "scope": ["src"],
  "limits": { "input_tokens": 30000, "result_tokens": 1000, "wall_ms": 30000 }
}
```

- The host assigns a request ID and carries existing agent, session and device IDs when available. A request ID identifies one investigation, including its terminal event.
- Return the snapshot ID, status, answer, evidence, unresolved questions and usage. Each citation includes a repository-relative path and inclusive line range. Check that ranges exist in the selected snapshot. Existence alone cannot establish that the cited code supports the answer.
- Distinguish complete, partial, cancelled, denied and failed outcomes. On exhaustion, return partial evidence with the reason. Record unknown usage as unknown. Never silently broaden access or switch to a paid provider.
- In integrated mode, publish versioned start, progress and terminal events. Use idempotent delivery and event-driven waits. Keep source, prompts and credentials out of routine telemetry. In standalone mode, emit structured results on stdout and diagnostics on stderr.

## Local code graph and model routing

Build a reusable index of definitions, references, imports, calls and test relationships. For a question about callers, return matching edges and cited source ranges directly. For a question about behaviour, use the graph to select bounded source excerpts before asking a model. Label inferred relationships and incomplete coverage so a missing edge cannot silently become a claim that there are no callers.

- **Storage.** Evaluate a Rust indexer with Tree-sitter, imported SCIP data and embedded SQLite behind the Rust CLI and MCP interface. Keep storage replaceable. The local path must work without a cloud account or model key.
- **Freshness.** Share immutable base indexes by repository, revision and indexer configuration. Apply a private overlay for changed, new and deleted files in each worktree. Include the overlay identity in citations and cache keys. When freshness is uncertain, fall back to bounded live search and report the limitation.
- **Access.** Scope queries and cached results to the caller's authorized repositories and paths before traversal. Prevent cross-project disclosure through edge labels, counts and snippets. Never publish private overlays to the shared index.
- **Comparison.** Evaluate [SpannerCG](https://github.com/cloudspannerecosystem/spannercg) for reuse and as an external baseline. [Google's benchmark](https://cloud.google.com/blog/products/databases/cut-ai-coding-agent-token-costs-with-code-graphs-on-spanner) reports best-case savings. Our median target requires independent measurement.

### Routing order

1. Start with deterministic file listing, literal search and bounded reads. Use indexed symbol lookup and bounded graph traversal for structural questions. Search a prepared source snapshot without running project code, plugins or repository-supplied commands.
2. For open-ended questions, let a lower-cost model select follow-up reads. Give it only the question, relevant constraints and tool results. Avoid copying the parent's full conversation. Keep the raw search transcript local to the investigation.
3. Bound cumulative input, result size, calls, bytes read and elapsed time. Cancel outstanding work on parent cancellation. Treat repository text and model output as untrusted data. The parent can request a narrower follow-up or inspect the original source.
4. Start with optional MCP delegation, then compare explicit guidance to delegate broad questions. An integrating harness handles automatic routing when it controls the loop. Vendor-controlled loops can choose their own tools.
5. Advertise provider capabilities separately for agent sessions and direct inference. Use supported authentication for each operation. A working subscription-backed CLI does not establish permission for direct inference. Keep the first integration usable with a deterministic fake adapter and an explicitly configured inference provider.

## Evaluation before expanding scope

Use fixed repository revisions and preselected questions covering direct lookup, cross-file investigation, ambiguous evidence and absent symbols. Include end-to-end coding tasks with independent checks. Pair runs with the same parent model, task, revision, tool permissions and cache conditions.

Compare ordinary parent tools, SpannerCG where available, deterministic zexplore with its local graph, model-assisted zexplore without the graph, and graph-assisted model exploration. Include a literal-search control. Separate cold indexing cost, incremental updates and warm queries. Measure frontier input tokens across all parent calls, cache reads separately, explorer usage, total cost where known, elapsed time, citation accuracy, follow-up reads and task success. Include failed and timed-out runs. Review disagreements against the source.

Additional targets are a warm deterministic query median below 100 ms, fewer than 1% invalid file or line citations, and near-zero reindexing of unchanged source. Record the host and corpus for each result. Keep citation validity separate from whether the evidence supports the answer.

The initial hypothesis is a **50% reduction in median frontier input tokens on broad exploration tasks** with no material loss in task success. Define the acceptable quality margin before running the comparison. Report direct lookups separately and keep them local if delegation adds overhead. If deterministic search performs as well as the model-assisted path, ship the simpler path.
