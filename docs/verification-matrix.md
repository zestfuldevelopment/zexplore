# zexplore verification matrix

[Requirements](requirements.md) · [Architecture](architecture.md) · [Milestones](milestones.md)

**31 checks planned. No results recorded.** Components describe proposed implementation responsibilities. Each heading identifies the acceptance milestone.

When recording a result, link the exact implementation revision, component or symbol, test name, environment, input fixture, expected and observed outcome, date and reviewer. Use Passed, Failed, Blocked or Unsupported. Preserve earlier evidence and rerun after relevant changes. Keep sensitive payloads out of reports.

## ZE-M0

| Requirement | Component | Verification method and expected result | Evidence |
| --- | --- | --- | --- |
| [EXP-COV-001](requirements.md#exp-cov-001) | Benchmark corpus | Rebuild a fixture from its manifest and reproduce its expected symbol set. | Pending |
| [EXP-COST-001](requirements.md#exp-cost-001) | Evaluation runner | Replay a known billing fixture with a missing field and check totals and unknowns. | Pending |

## ZE-M1

| Requirement | Component | Verification method and expected result | Evidence |
| --- | --- | --- | --- |
| [EXP-ACC-001](requirements.md#exp-acc-001) | Symbol resolver | Use duplicate names in two modules and check the chosen declaration and line. | Pending |
| [EXP-ACC-002](requirements.md#exp-acc-002) | Reference engine | Compare a real call, a comment and a shadowing local against labelled occurrences. | Pending |
| [EXP-FRESH-001](requirements.md#exp-fresh-001) | Index updater | Rename an exported function, delete a caller and compare incremental output with a clean rebuild. | Pending |
| [EXP-FRESH-002](requirements.md#exp-fresh-002) | Index reader | Switch revisions during a query and assert the result refers to a single generation. | Pending |
| [EXP-EVD-001](requirements.md#exp-evd-001) | Citation builder | Reopen each citation against pinned files with Unicode and mixed line endings and compare contents. | Pending |
| [EXP-PERF-001](requirements.md#exp-perf-001) | Query engine | Run the pinned suite after warm-up and publish sample count, median and p95 separately from indexing. | Pending |
| [EXP-PERF-002](requirements.md#exp-perf-002) | Incremental indexer | Repeat indexing with no edits and verify no unchanged file is reparsed. | Pending |
| [EXP-PRIV-001](requirements.md#exp-priv-001) | Local engine | Use a network-disabled fixture with a harmless build marker and confirm the marker is untouched. | Pending |
| [EXP-DET-001](requirements.md#exp-det-001) | Ranker | Shuffle discovery order and compare ranked paths and tie breaks across runs. | Pending |
| [EXP-RES-001](requirements.md#exp-res-001) | Index store | Interrupt a write before publication and confirm the prior complete generation remains readable. | Pending |

## ZE-M2

| Requirement | Component | Verification method and expected result | Evidence |
| --- | --- | --- | --- |
| [EXP-ACC-003](requirements.md#exp-acc-003) | Graph traversal | Compare callers and callees on a diamond graph containing a cycle. | Pending |
| [EXP-ACC-004](requirements.md#exp-acc-004) | Impact analysis | Compare a SCIP fixture and a syntax-only fixture and inspect edge labels. | Pending |
| [EXP-COV-002](requirements.md#exp-cov-002) | Coverage reporter | Include an unsupported file and a broken source file and require a partial-coverage indication. | Pending |
| [EXP-COV-003](requirements.md#exp-cov-003) | Result formatter | Compare an absent symbol on a complete fixture with a query stopped at its limit. | Pending |
| [EXP-EVD-002](requirements.md#exp-evd-002) | MCP adapter | Normalize transport fields and compare both responses to one golden answer. | Pending |
| [EXP-ISO-001](requirements.md#exp-iso-001) | Query scope | Use an excluded module and verify no hidden path, snippet or edge count leaks. | Pending |
| [EXP-PRIV-003](requirements.md#exp-priv-003) | Diagnostics | Seed synthetic markers and inspect logs on both success and parser failure. | Pending |
| [EXP-DET-002](requirements.md#exp-det-002) | Graph builder | Replay a sequence of edits and compare normalized node and edge sets after each generation. | Pending |
| [EXP-RES-002](requirements.md#exp-res-002) | Request supervisor | Cancel during traversal and inspect outstanding workers, terminal count and status. | Pending |

## ZE-M3

| Requirement | Component | Verification method and expected result | Evidence |
| --- | --- | --- | --- |
| [EXP-EVD-003](requirements.md#exp-evd-003) | Answer composer | Blind-review a question with missing implementation code and reject unsupported certainty. | Pending |
| [EXP-COST-002](requirements.md#exp-cost-002) | Investigation planner | Exhaust each limit independently and check for a bounded partial response with the correct reason. | Pending |
| [EXP-COST-003](requirements.md#exp-cost-003) | Provider router | Remove the configured model and verify explicit failure with no substitute request. | Pending |
| [EXP-PRIV-002](requirements.md#exp-priv-002) | Provider gateway | Capture mock requests and check excluded source and unrelated parent history are absent. | Pending |
| [EXP-RES-003](requirements.md#exp-res-003) | Investigation supervisor | Have a fake model request recursive delegation and confirm no additional investigation starts. | Pending |

## ZE-M4

| Requirement | Component | Verification method and expected result | Evidence |
| --- | --- | --- | --- |
| [EXP-FRESH-003](requirements.md#exp-fresh-003) | Overlay manager | Apply all three edits and compare against a separately rebuilt snapshot. | Pending |
| [EXP-ISO-002](requirements.md#exp-iso-002) | Cache manager | Warm a privileged worktree and repeat from a restricted worktree. Compare with a cold restricted query. | Pending |
| [EXP-ISO-003](requirements.md#exp-iso-003) | Repository router | Remove access to one dependency and confirm cached results respect that change. | Pending |

## ZE-M5

| Requirement | Component | Verification method and expected result | Evidence |
| --- | --- | --- | --- |
| [EXP-PERF-003](requirements.md#exp-perf-003) | Evaluation runner | Check the published timing report against per-phase traces, including timeouts. | Pending |
| [EXP-COST-004](requirements.md#exp-cost-004) | Evaluation runner | Compare paired baseline and assisted runs. Publish failures, total cost and quality even when savings miss the target. | Pending |
