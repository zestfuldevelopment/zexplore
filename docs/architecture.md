# zexplore architecture

**Proposed design** · [Requirements](requirements.md) · [Verification](verification-matrix.md) · [Milestones](milestones.md)

## From a query to evidence

The Rust CLI and stdio MCP server call the same query engine. A local index maps definitions, references and call edges to an identified snapshot. Structural answers require no model. For open-ended questions, an explicitly enabled investigator can choose further reads within the parent budget.

For example, a query about the callers of a parser can return two resolved edges and one unresolved dynamic call. A client can show the two citations immediately and label the result incomplete. If the file changes while the query runs, citations still refer to the generation that answered the query.

## zexplore request and result contract

The CLI and MCP tool call the same implementation. Whoever launches zexplore grants access to a workspace. A request can narrow that access and lower the limits, and can never widen either. A scope inside an MCP request is not a grant.

From ZE-M2 a request is structured (EXP-API-001):

```json
{
  "version": 1,
  "operation": "callers",
  "target": { "name": "parse_config", "path": "src/config.rs" },
  "depth": 2,
  "scope": ["src"],
  "limits": { "results": 200, "bytes_read": 50000000, "wall_ms": 5000 },
  "correlation_id": "3f0c8a52-6d1e-4b7a-9c55-0e2f7d9b1a64"
}
```

From ZE-M3 a request can carry a free-text question instead:

```json
{
  "version": 1,
  "question": "Where is pane activity tracked?",
  "scope": ["src"],
  "limits": { "input_tokens": 30000, "result_tokens": 1000, "wall_ms": 30000 }
}
```

- **Operations.** Definitions, references and literal search work from ZE-M1. Callers, callees, dependencies, impact, tests and a path between two symbols arrive in ZE-M2. `target.path` is optional. If a name matches several symbols, return them all as candidates and mark the answer partial. A path answer uses the fewest edges, prefers a certain path to a possible one, and breaks ties by the [result order](design/graph-semantics.md#queries).
- **Result.** Return the request ID, status, snapshot identity, answer, evidence, completeness with its reasons, and usage. Each citation has a repository-relative path and an inclusive line range that exists in the selected snapshot. Existence alone cannot establish that the cited code supports the answer.
- **Status.** One of complete, partial, cancelled, denied or failed. An empty answer also says whether it is verified or unknown. An unsupported or invalid request gets an ordinary result with status failed and the reason, not a transport error.
- **Exhaustion.** Return partial evidence with the reason. Record unknown usage as unknown. Never silently broaden access or switch to a paid provider.
- **Equivalence.** The two transports may differ only in framing, request ID, correlation ID and timings. Everything else must match (EXP-EVD-002, EXP-PLAT-005).
- **Events.** In integrated mode, publish versioned start, progress and terminal events. Use idempotent delivery and event-driven waits. Keep source, prompts and credentials out of routine telemetry. In standalone mode, emit structured results on stdout and diagnostics on stderr.

### Request IDs and cancellation

zexplore creates its own request ID in every mode (EXP-API-002). It identifies one request, including its terminal record. A caller may add a correlation ID, written as a lowercase UUID. zexplore echoes it on every event and result and does nothing else with it: two requests with the same correlation ID are two requests. A malformed one is refused before any work starts, and the error does not repeat the value.

The [MCP specification](https://modelcontextprotocol.io/specification/2026-07-28/basic/utilities/cancellation) (revision 2026-07-28, documented) limits what a stdio server can send:

| Situation | CLI | MCP over stdio |
| --- | --- | --- |
| Return the request ID early | In the start event | In a progress message, but only if the client supplied a progress token. Otherwise with the result. |
| Cancel | Interrupt the process | The client sends `notifications/cancelled` with its own JSON-RPC ID, so it does not need the zexplore ID. |
| Report a cancelled outcome | In the terminal event | The server should not reply. The outcome goes to the terminal record. |

The MCP server keeps one terminal record per request while it runs, up to a fixed number (EXP-RES-004). For a cancelled call that record is the one terminal result EXP-RES-002 requires. A tool lists them with status, usage and both IDs. The caller finds its own entry, so a correlation ID is never a lookup key. Records hold no source or prompts. If the server is killed, the outcome is unknown.

MCP tasks would cover this too, but they are an optional extension. Do not depend on them.

### Limits

| Limit | Unit | From |
| --- | --- | --- |
| `results` | Returned symbols, sites or matches | ZE-M2 |
| `bytes_read` | Bytes of repository files read for the request | ZE-M2 |
| `wall_ms` | Milliseconds from acceptance to the terminal record | ZE-M2 |
| `input_tokens`, `output_tokens` | Provider tokens, summed over every call in the request | ZE-M3 |
| `result_tokens` | Tokens in the answer returned to the caller, counted with a named tokenizer | ZE-M3 |
| `reads`, `calls` | Follow-up reads and provider calls | ZE-M3 |

The effective limit is the smaller of the launch limit and the request limit. Every limit is hard. Before each provider call, reserve the most it could use. If the remaining limit cannot cover that, or the provider gives no upper bound, do not make the call (EXP-COST-005).

The first cause recorded ends the request. If several are pending at the same check, take them in this order: denied, failed, cancelled, `wall_ms`, `input_tokens`, `output_tokens`, `calls`, `reads`, `bytes_read`, `result_tokens`, `results`. Discard a provider reply that arrives after the end, but count its usage.

### Snapshot identity

Every result from an index names the bytes that were indexed (EXP-FRESH-005): a snapshot digest with its rule name, a configuration digest, the base revision, and whether the authorized scope has uncommitted changes. The configuration digest covers the parser versions, language settings and ignore rules that apply to the scope. A local generation number never appears in a citation.

The merged [tree digest](design/graph-semantics.md#what-the-tree-digest-covers) covers pinned commits and fixtures. A working tree uses a second rule, `zexplore-worktree-1`. It is SHA-256 over the line `zexplore-worktree-1\n`, then one line per entry sorted by the UTF-8 bytes of the path:

| Entry | Line |
| --- | --- |
| Regular file that is tracked, or untracked and not ignored | `file <SHA-256 of the bytes on disk>  <path>\n` |
| Symlink or junction | `link <SHA-256 of the target text>  <path>\n`. It is not followed. |
| Submodule | `submodule <checked-out commit>  <path>\n`. Its files are not indexed as part of this repository, and the result says so. |
| File that could not be read | `unread -  <path>\n`. The answer is partial. |

- **Bytes on disk, not Git blobs.** Line ranges must match the bytes that were indexed (EXP-PLAT-003). LF and CRLF checkouts of one commit therefore have different digests.
- **Only the authorized scope counts.** A digest of the whole tree would change when a withheld file changes, and so reveal it (EXP-ISO-001).
- **Not covered:** file modes, empty directories and ignored files. Paths that are not UTF-8 or contain a newline are not supported and are reported as skipped.
- **Comparing products.** Two digests can be compared only if their rule names and scopes match. Otherwise the answer is "cannot tell", never "different". A tool that runs code may need file modes and can keep its own rule. Both can still compare the base revision and the uncommitted-changes flag.

## Local code graph and model routing

Build a reusable index of definitions, references, imports, calls and test relationships. For a question about callers, return matching edges and cited source ranges directly. For a question about behaviour, use the graph to select bounded source excerpts before asking a model. Give every edge an [evidence class](design/graph-semantics.md#evidence-classes-for-tools) and disclose incomplete coverage, so a missing edge cannot silently become a claim that there are no callers.

- **Storage.** Evaluate a Rust indexer with Tree-sitter, imported SCIP data and embedded SQLite behind the Rust CLI and MCP interface. Keep storage replaceable. The local path must work without a cloud account or model key. A prepared index must also open from a read-only location (EXP-PLAT-006). **Provisional:** the storage choice is in review in [PR 3](https://github.com/zestfuldevelopment/zexplore/pull/3) and the parser choice in [PR 5](https://github.com/zestfuldevelopment/zexplore/pull/5).
- **Compiler data.** Producing SCIP data can run project code, such as build scripts and macros. zexplore therefore only reads a file the user supplies and never runs a producer (EXP-PRIV-004). The user runs the producer, outside zexplore, and accepts what it executes. Data that does not state its inputs, or was made from another snapshot or configuration, cannot confirm an edge.
- **Freshness.** From ZE-M1, index the current bytes of the one active worktree, including uncommitted changes (EXP-FRESH-004). Check for changes before each query. Update first if few files changed. Otherwise return a partial result that names the stale files.
- **Sharing.** From ZE-M4, share immutable base indexes by repository, revision and indexer configuration. Apply a private overlay for changed, new and deleted files in each worktree. Include the overlay identity in citations and cache keys.
- **Fallback.** When the index is missing, locked or stale, a bounded search of the current bytes may answer instead (EXP-FRESH-006). It is a separate result that gives the digest of each file it cites, because it does not read the whole scope. It reports text matches and claims no graph edges, and an empty one is always unknown.
- **Access.** Scope queries and cached results to the caller's authorized repositories and paths before traversal. Prevent cross-project disclosure through edge labels, counts and snippets. Never publish private overlays to the shared index.
- **Comparison.** Measure [CodeGraph](https://github.com/colbymchenry/codegraph), which runs locally over MCP, as the external graph baseline. Compare [SpannerCG](https://github.com/cloudspannerecosystem/spannercg), which derives from CodeGraph, from its source and documentation only. The project owner decided on 2026-12-22 not to run it, because published terms for its local database may restrict publishing measurements. [Google's benchmark](https://cloud.google.com/blog/products/databases/cut-ai-coding-agent-token-costs-with-code-graphs-on-spanner) reports best-case savings. Our median target requires independent measurement. **Provisional:** the report on both tools is in review in [PR 6](https://github.com/zestfuldevelopment/zexplore/pull/6).

### Routing order

1. Start with deterministic file listing, literal search and bounded reads. Use indexed symbol lookup and bounded graph traversal for structural questions. Search a prepared source snapshot without running project code, plugins or repository-supplied commands.
2. For open-ended questions, let a lower-cost model select follow-up reads. Give it only the question, relevant constraints and tool results. Avoid copying the parent's full conversation. Keep the raw search transcript local to the investigation.
3. Bound cumulative input, result size, calls, bytes read and elapsed time. Cancel outstanding work on parent cancellation. Treat repository text and model output as untrusted data. The parent can request a narrower follow-up or inspect the original source.
4. Start with optional MCP delegation, then compare explicit guidance to delegate broad questions. An integrating harness handles automatic routing when it controls the loop. Vendor-controlled loops can choose their own tools.
5. Advertise provider capabilities separately for agent sessions and direct inference. Use supported authentication for each operation. A working subscription-backed CLI does not establish permission for direct inference. Keep the first integration usable with a deterministic fake adapter and an explicitly configured inference provider.

## Evaluation before expanding scope

The [evaluation protocol](evaluation/protocol.md) is the authority for arms, metrics, gates and statistics. This section gives the intent.

Use fixed repository revisions and preselected questions covering direct lookup, cross-file investigation, ambiguous evidence and absent symbols. Include end-to-end coding tasks with independent checks. Pair runs with the same parent model, task, revision, tool permissions and cache conditions.

Compare ordinary parent tools, CodeGraph, deterministic zexplore with its local graph, model-assisted zexplore without the graph, and graph-assisted model exploration. Include a literal-search control. Separate cold indexing cost, incremental updates and warm queries. Measure [frontier input tokens](evaluation/protocol.md#42-frontier-input-tokens) across the parent and every delegate on a frontier model, cache reads separately, explorer usage, total cost where known, elapsed time, citation accuracy, follow-up reads and task success. Include failed and timed-out runs. Review disagreements against the source.

Additional targets are a warm deterministic query median below 100 ms on the [performance reference](verification-matrix.md#performance-reference), and no parsing of unchanged source while the parser and configuration still match. zexplore itself must return no invalid citation (EXP-EVD-001). The protocol separately reports how many citations in an agent's final answers are invalid, with a target below 1%. An agent can mistype a citation that zexplore returned correctly. Record the host and corpus for each result. Keep citation validity separate from whether the evidence supports the answer.

The initial hypothesis is a **50% reduction in median frontier input tokens on broad exploration tasks** with no material loss in task success. The protocol fixes the [quality margin](evaluation/protocol.md#8-quality-margin-and-sample-size) before the runs it judges and allows an inconclusive verdict. Report direct lookups separately and keep them local if delegation adds overhead. If deterministic search performs as well as the model-assisted path, ship the simpler path.

Measured runs are staged, and each stage needs approval. So far the project owner has approved only the closed-book screen and the pilot, up to 200 runs. The 288-run baseline needs a new decision, based on the usage those runs report.
