# zexplore requirements

[Architecture](architecture.md) · [Milestones](milestones.md) · [Verification matrix](verification-matrix.md)

**Proposed obligations · 36 requirements**

Each ID names a testable outcome. The milestone identifies the first planned acceptance point. All results start pending. Keep an ID when refining its wording. If its meaning changes, allocate a new ID and retain the retired one with a successor link.

## Accuracy

### EXP-ACC-001

Resolve definitions by qualified identity within the selected snapshot.

[ZE-M1 · Symbol resolver](verification-matrix.md#ze-m1)

### EXP-ACC-002

Distinguish a resolved reference from a text match.

[ZE-M1 · Reference engine](verification-matrix.md#ze-m1)

### EXP-ACC-003

Return call direction and distinct reachable symbols within a requested depth.

[ZE-M2 · Graph traversal](verification-matrix.md#ze-m2)

### EXP-ACC-004

Label inferred dependencies and suggested tests separately from compiler-confirmed edges.

[ZE-M2 · Impact analysis](verification-matrix.md#ze-m2)

## Coverage

### EXP-COV-001

Pin snapshots, expected answers and unsupported cases before judging performance.

[ZE-M0 · Benchmark corpus](verification-matrix.md#ze-m0)

### EXP-COV-002

Expose skipped files, parse failures and unresolved references in affected queries.

[ZE-M2 · Coverage reporter](verification-matrix.md#ze-m2)

### EXP-COV-003

Distinguish verified empty results from unknown or truncated results.

[ZE-M2 · Result formatter](verification-matrix.md#ze-m2)

## Freshness

### EXP-FRESH-001

Remove stale definitions and edges after deletion or rename.

[ZE-M1 · Index updater](verification-matrix.md#ze-m1)

### EXP-FRESH-002

Identify the revision and configuration used by every result.

[ZE-M1 · Index reader](verification-matrix.md#ze-m1)

### EXP-FRESH-003

Include new, changed and deleted files in the active worktree view.

[ZE-M4 · Overlay manager](verification-matrix.md#ze-m4)

## Evidence

### EXP-EVD-001

Resolve every cited path and line interval inside the recorded snapshot.

[ZE-M1 · Citation builder](verification-matrix.md#ze-m1)

### EXP-EVD-002

Preserve references, completeness and snapshot identity across CLI and MCP.

[ZE-M2 · MCP adapter](verification-matrix.md#ze-m2)

### EXP-EVD-003

Link substantive claims to evidence and mark unresolved questions explicitly.

[ZE-M3 · Answer composer](verification-matrix.md#ze-m3)

## Isolation

### EXP-ISO-001

Restrict traversal and output to permitted paths, including indirect graph edges.

[ZE-M2 · Query scope](verification-matrix.md#ze-m2)

### EXP-ISO-002

Separate private overlays and permission scopes in cache keys.

[ZE-M4 · Cache manager](verification-matrix.md#ze-m4)

### EXP-ISO-003

Require authorization for each repository in a cross-project query.

[ZE-M4 · Repository router](verification-matrix.md#ze-m4)

## Performance

### EXP-PERF-001

Target a median warm deterministic query below 100 ms on a declared reference corpus and host.

[ZE-M1 · Query engine](verification-matrix.md#ze-m1)

### EXP-PERF-002

Reuse unchanged inputs where the parser and configuration still match.

[ZE-M1 · Incremental indexer](verification-matrix.md#ze-m1)

### EXP-PERF-003

Report cold build, update, warm lookup and end-to-end task latency separately.

[ZE-M5 · Evaluation runner](verification-matrix.md#ze-m5)

## Economics

### EXP-COST-001

Account for parent and delegate usage separately, including cache reads and unknown values.

[ZE-M0 · Evaluation runner](verification-matrix.md#ze-m0)

### EXP-COST-002

Enforce request limits on reads, bytes, model input, output and elapsed time.

[ZE-M3 · Investigation planner](verification-matrix.md#ze-m3)

### EXP-COST-003

Use only configured inference routes and never silently escalate to paid inference.

[ZE-M3 · Provider router](verification-matrix.md#ze-m3)

### EXP-COST-004

Measure the 50% median frontier-input reduction hypothesis against a predeclared task-quality margin.

[ZE-M5 · Evaluation runner](verification-matrix.md#ze-m5)

## Privacy

### EXP-PRIV-001

Answer deterministic queries offline without credentials or repository execution.

[ZE-M1 · Local engine](verification-matrix.md#ze-m1)

### EXP-PRIV-002

Send only authorized, scoped evidence to an approved destination.

[ZE-M3 · Provider gateway](verification-matrix.md#ze-m3)

### EXP-PRIV-003

Omit prompts, raw source and credentials from ordinary logs.

[ZE-M2 · Diagnostics](verification-matrix.md#ze-m2)

## Determinism

### EXP-DET-001

Return a stable order for identical inputs and configuration.

[ZE-M1 · Ranker](verification-matrix.md#ze-m1)

### EXP-DET-002

Produce equivalent graph answers for incremental and clean builds.

[ZE-M2 · Graph builder](verification-matrix.md#ze-m2)

## Resilience

### EXP-RES-001

Publish each index generation atomically.

[ZE-M1 · Index store](verification-matrix.md#ze-m1)

### EXP-RES-002

Propagate cancellation and emit one terminal result per request.

[ZE-M2 · Request supervisor](verification-matrix.md#ze-m2)

### EXP-RES-003

Bound the explorer to one investigation level.

[ZE-M3 · Investigation supervisor](verification-matrix.md#ze-m3)

## Cross-platform requirements

See the [native targets and evidence rules](verification-matrix.md#native-targets).

### EXP-PLAT-001

Keep a portable labelled corpus with fixed source bytes, expected identities, ordered results and explicit filesystem assumptions.

[ZE-M0 · Evaluation runner](verification-matrix.md#ze-m0)

### EXP-PLAT-002

Retain repository-relative identity across separators, case rules and Unicode spellings. Surface collisions explicitly without merging files or following aliases outside scope.

[ZE-M1 · Repository walker](verification-matrix.md#ze-m1)

### EXP-PLAT-003

Resolve line ranges against the exact indexed bytes for both LF and CRLF checkouts.

[ZE-M1 · Citation builder](verification-matrix.md#ze-m1)

### EXP-PLAT-004

Preserve a complete readable index across interrupted replacement and concurrent readers on native filesystems.

[ZE-M1 · Index store](verification-matrix.md#ze-m1)

### EXP-PLAT-005

Produce equivalent ordered evidence and completion state across native hosts and transports for the same snapshot and query.

[ZE-M2 · CLI and MCP adapters](verification-matrix.md#ze-m2)
