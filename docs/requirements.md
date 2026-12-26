# zexplore requirements

[Architecture](architecture.md) · [Milestones](milestones.md) · [Verification matrix](verification-matrix.md)

**Proposed obligations · 63 requirements, 1 retired**

Each ID names a testable outcome. The milestone identifies the first planned acceptance point. All results start pending. Keep an ID when refining its wording. If its meaning changes, allocate a new ID and retain the retired one with a successor link.

Two documents define the terms used here. [Graph semantics](design/graph-semantics.md) covers definitions, references, calls, evidence classes and completeness. The [evaluation protocol](evaluation/protocol.md) covers frontier input tokens, usage fields, the quality margin and the rules for a verdict.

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

### EXP-ACC-005

Measure precision and recall for definitions and references on the labelled corpus, by language and evidence class, against floors declared before the run. Include calls from ZE-M2.

[ZE-M1 · Corpus scorer](verification-matrix.md#ze-m1)

### EXP-ACC-006

Give every returned definition, reference and edge one [evidence class](design/graph-semantics.md#evidence-classes-for-tools) and name its producer and version.

[ZE-M1 · Reference engine](verification-matrix.md#ze-m1)

### EXP-ACC-007

Return a shortest path between two symbols with evidence for each edge. When there is none, say whether that is verified or unknown.

[ZE-M2 · Graph traversal](verification-matrix.md#ze-m2)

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

### EXP-COV-004

Beside the status of an answer about who uses a symbol, such as references or callers, say in a field of its own whether every written place is accounted for. A written place is a place in the covered files that writes the symbol's name, or another name that an import or export gives it. The statement covers the subject and every symbol that the search expanded. Without a single resolved subject, an answer does not say that the places are accounted for.

- **Speak only of written places.** Neither the field's name nor any text about it says or suggests that nothing else uses the symbol. Code can use a symbol without writing its name.
- **Prove every place.** A place is accounted for only if one of these holds:
  - it defines or declares the symbol, or is a use that the answer lists;
  - evidence shows that it [means something else](design/graph-semantics.md#written-places), or, in a question about calls, that it is an import, a re-export or a use as a type;
  - it is in a comment, a string or a data file, and the answer lists it as such. A place in a string or a data file is listed as a possible use.

  A guess, or no record at all, shows nothing. A call that names a method which the symbol overrides does not mean something else. A place that takes the symbol as a value, as `run(parse)` or `return parse` does, can lead to a call that never writes the name. A question about calls does not excuse it: the answer lists it as a possible use, or the statement is false.
- **State the files.** Name the files that the statement covers and their state. It is false if a file that the caller may read is new or changed since it was indexed, or if a covered file could not be searched or can write the name in a form that zexplore does not decode. Count those covered files. It is also false if a place may give the symbol a name that zexplore cannot follow. That place can be outside the requested folder, and then its file is not named. The formats that the published list does not search, such as images, are not covered. The answer says so, with the number of such files in the requested scope.
- **Identify the covered files.** Whenever the field is present, include `files.digest` and its rule name. Compute the digest over the sorted paths of the covered files within both the requested scope and the caller's grant. This lets readers check whether two answers under the same rule cover the same set of paths.
- **Act on `accounted_for`.** Use this boolean to decide whether every written place is accounted for. It must be false if `files.counts_complete` is false, `unaccounted.lower_bound` is true, or at least one of `files.unsearched`, `files.undecoded` or `files.changed` is greater than zero. A `complete` answer must never say false. A positive `files.not_covered` count alone, for example for an image, leaves it true.
- **Name the languages.** List the languages of the covered source files. Before releasing the field, measure the rules for every supported source language, including Rust, and measure each new language before supporting it for questions about uses. If the rules for written places have not been measured for any one of them, the statement is false and names each unmeasured language as a reason.
- **Give the rules a whole number.** Report it as `rules_version`. A reader can require a minimum number independently of the result version. A true statement under a higher number promises at least as much as under a lower one. Raise the number whenever a fix corrects a case that could have wrongly said true. Keep it when adding another way to prove a place under the same rules. The promise is the text of EXP-COV-004. From the first release with the field, weakening that promise requires a new field or a new result version.
- **Show the gap.** It is false if a limit keeps a use or a listed place out of the answer. When it is false, count the places that are not accounted for, list the first ones, and say when the count may be too low. A missing field means unknown.
- **Change nothing else.** `complete`, its meaning and version 1 of the result stay as they are. Nothing in the field comes from outside the caller's grant (EXP-ISO-001).

[ZE-M2 · Coverage reporter](verification-matrix.md#ze-m2)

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

### EXP-FRESH-004

Answer from the current bytes of the active worktree, including new, changed and deleted files, or return a partial result that names the known stale files and says whether that list is complete.

[ZE-M1 · Index updater](verification-matrix.md#ze-m1)

### EXP-FRESH-005

Give every result from an index a versioned digest of the exact bytes in its authorized scope, whether that scope has uncommitted changes, and whether it holds exactly one commit. Give the base revision and Git tree ID only to a caller granted the whole repository.

[ZE-M1 · Index reader](verification-matrix.md#ze-m1)

### EXP-FRESH-006

When the index cannot serve the current snapshot, return either a bounded search of the current bytes as a separately identified result, or a partial result that names the limitation and the known stale files as in EXP-FRESH-004. Never mix the two.

[ZE-M2 · Query engine](verification-matrix.md#ze-m2)

### EXP-FRESH-007

Let a caller ask, without running a query or updating the index, whether the current files in the requested scope and the current configuration match one generation of the index. Answer "match" only if the bytes of every file were compared and none was added or missing, "differ" if any difference was found, and "not checked" otherwise. With "differ", say whether files, configuration or both were found to differ. In the same answer, return that generation's snapshot digest for the same scope, with its rule name, and its configuration digest.

[ZE-M2 · Index reader](verification-matrix.md#ze-m2)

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

## Requests

### EXP-API-001

Accept a versioned structured request that names the operation, target and depth through both CLI and MCP. Return an unsupported or invalid request as an ordinary failed result with a stable reason code, without starting work or using any budget.

[ZE-M2 · Request parser](verification-matrix.md#ze-m2)

### EXP-API-002

Create a request ID for every request and return it as early as the transport allows. Echo an optional caller correlation ID, and never use it for identity, access, lookup or cancellation.

[ZE-M2 · Request supervisor](verification-matrix.md#ze-m2)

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

Target a median warm deterministic query below 100 ms on a declared [reference corpus and host](verification-matrix.md#performance-reference).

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

Measure the 50% median [frontier-input](evaluation/protocol.md#42-frontier-input-tokens) reduction hypothesis against a predeclared [task-quality margin](evaluation/protocol.md#81-why-10-points-with-a-5-point-floor).

[ZE-M5 · Evaluation runner](verification-matrix.md#ze-m5)

### EXP-COST-005

Reserve the largest possible use before each provider call. Refuse the call when a remaining limit cannot cover it. Treat each retry as a new call.

[ZE-M3 · Investigation planner](verification-matrix.md#ze-m3)

### EXP-COST-006

Record the provider's request ID for each provider call and mark each usage value measured, estimated or missing.

[ZE-M3 · Provider gateway](verification-matrix.md#ze-m3)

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

### EXP-PRIV-004

Import compiler data only from a file the user supplies, and never run the tool that produces it. Data that does not match the current snapshot and configuration cannot confirm an edge.

[ZE-M2 · Compiler data importer](verification-matrix.md#ze-m2)

### EXP-PRIV-005

Let a request name the destinations it permits, or none. Never send data to any other. If no permitted destination can serve the request, refuse before sending anything. Name each destination used in the result. If the request gives no list, say that it set no limit on destinations.

[ZE-M3 · Provider gateway](verification-matrix.md#ze-m3)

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

### EXP-RES-004

Keep one terminal record for each request that the caller can match to its own call, so that the outcome and usage of a cancelled request stay readable when the transport allows no reply.

[ZE-M2 · Request supervisor](verification-matrix.md#ze-m2)

### EXP-RES-005

**Retired.** Replaced by [EXP-RES-008](#exp-res-008), which lets the user remove such an index. The approved text was: Give every index a format version and check it before any write. Never change or delete an index whose version is missing, unknown or different. Build a separate one, or report the index as unusable.

[Retired](verification-matrix.md#retired)

### EXP-RES-006

Before opening an index, take a shared lock on a separate lock file, and hold it until the index is closed. Record there when the index was last used. Never change how that file is named or locked, so that every later version can tell when an index is in use. In a read-only location, take the lock if the file exists, and create and record nothing. An exported copy has no lock file.

[ZE-M1 · Index store](verification-matrix.md#ze-m1)

### EXP-RES-007

Let the user list this repository's leftover indexes with their sizes and, after confirming, remove them. Remove only an index that carries zexplore's marker and whose lock shows that nobody uses it. Keep every other one and give the reason. Never start a removal for a repository's settings or an MCP request.

[ZE-M2 · Index store](verification-matrix.md#ze-m2)

### EXP-RES-008

Give every index a format version and check it before any write. Never change or delete an index whose version is missing, unknown or different, except when the user removes it through EXP-RES-007. Build a separate one, or report the index as unusable.

[ZE-M1 · Index store](verification-matrix.md#ze-m1)

## Settings

### EXP-CFG-001

Give every stored settings file a format version. Refuse to run on a missing or unknown version, before changing any file. Let the user turn repository settings off at launch, but never let a repository or a request do so.

[ZE-M2 · Settings loader](verification-matrix.md#ze-m2)

### EXP-CFG-002

Combine limits on access, destinations and budget to the strictest of the sources that were read. Settings from a repository can never widen the paths searched, the model route or the budget.

[ZE-M2 · Settings loader](verification-matrix.md#ze-m2)

### EXP-CFG-003

Name the kind of source that set each value in effect. For a settings file outside the caller's grant, never give its path, or anything in it except values in effect and its format version. Never reveal that a repository settings file exists outside the grant.

[ZE-M2 · Settings loader](verification-matrix.md#ze-m2)

### EXP-CFG-004

Document the order in which ordinary settings apply and how limits combine, and keep the behaviour the same as the document.

[ZE-M2 · Settings loader](verification-matrix.md#ze-m2)

## Releases

### EXP-REL-001

Every released artifact names its public source commit, toolchain, locked dependencies and target, and can be rebuilt from them. List every difference between the released and the rebuilt artifact.

[ZE-M2 · Release process](verification-matrix.md#ze-m2)

## Evaluation

### EXP-EVAL-001

Freeze the metrics, gates, quality margin, questions and answer key before any run they judge, and detect every later change.

[ZE-M0 · Evaluation runner](verification-matrix.md#ze-m0)

### EXP-EVAL-002

Capture Claude Code and Codex baselines under the evaluation protocol, including failures, exclusions and unavailable arms.

[ZE-M0 · Evaluation runner](verification-matrix.md#ze-m0)

### EXP-EVAL-003

Compare index inputs, existing graph tools and storage options against a written rubric. Record each choice with its reason and state what was measured and what was only read.

[ZE-M0 · Decision records](verification-matrix.md#ze-m0)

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

### EXP-PLAT-006

Answer from a prepared index in a read-only location without creating files beside it.

[ZE-M2 · Index store](verification-matrix.md#ze-m2)
