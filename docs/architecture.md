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

- **Operations.** Definitions, references and literal search work from ZE-M1. Callers, callees, dependencies, impact, tests, a path between two symbols and `status` arrive in ZE-M2. `target.path` is optional and names the file that defines the symbol. `definitions` returns every symbol with the name, and that can be a complete answer. The other operations on a name start from one symbol. If several match, return them all as candidates and mark the answer partial. For `references`, list the sites of all candidates and identify the symbol each site names. A path answer uses the fewest edges, prefers a certain path to a possible one, and breaks ties by the [result order](design/graph-semantics.md#queries).
- **[Dependencies, impact and tests](design/graph-semantics.md#dependencies-impact-and-relevant-tests)** (EXP-ACC-004) also accept `target.path` alone, which selects the whole file. A path alone is `invalid` for other operations. Dependencies follow written uses and include the bodies that construction runs. Impact reverses those uses. Both use the default depth of callers. For a file they return files and count file crossings along symbol paths. Tests select entry points from impact and can also suggest tests with reasons and citations. Without a depth they walk to the end within the request limits. A test in the start is at depth zero even though a requested depth of zero is `invalid`. Keep these results separate from compiler-confirmed edges.
- **The three ZE-M1 operations** are called `definitions`, `references` and `search`. The first two take `target.name` and an optional `target.path`. `search` takes `target.text` instead, for example `{"version": 1, "operation": "search", "target": {"text": "TODO"}}`. It finds that exact text within one line, with case, and is not a pattern. It returns every place where the text starts, and matches do not overlap. It searches every text file in scope, whatever its format. Text that is empty or contains a line break is `invalid`. None of the three has a depth. A request that gives a depth of 1 or more is `unsupported`, and one that gives 0 or anything else that is not a depth is `invalid`, as for every operation. The CLI and MCP accept these requests from ZE-M2. Before that, a test can pass them straight to the query engine.
- **Nothing in a request is ignored.** An unknown field, a repeated key, a `null` or a value of the wrong type is `invalid`, at every level. Otherwise a misspelled limit would be dropped without a word. Check the text as it was received, because reading JSON first can lose a repeated key. If `correlation_id` is repeated, the error repeats neither value.
- **Order of checks.** First JSON that cannot be read, then a malformed or repeated `correlation_id`, then a missing, malformed or repeated `version`: all `invalid`. Next, a version that zexplore does not know is `unsupported`, whatever else the request holds, because a later version can have fields and rules that this one does not know. The rule above applies to the rest of the request only after that. Unknown keys in MCP `_meta` are ignored, because other products put theirs there.
- **Result.** Return the result version, the request ID, status, snapshot identity, answer, evidence, completeness with its reasons, and usage. Each citation has a repository-relative path and an inclusive line range that exists in the selected snapshot. Existence alone cannot establish that the cited code supports the answer. From ZE-M2, an answer about who uses a symbol also says, in a field of its own, whether every written place is accounted for ([EXP-COV-004](requirements.md#exp-cov-004)). The field has no name yet, and nothing returns it.
- **Status.** One of complete, partial, cancelled, denied or failed. An empty answer also says whether it is verified or unknown. An unsupported or invalid request gets an ordinary result with status failed and a [reason code](#reason-codes), not a transport error.
- **Exhaustion.** Return partial evidence with the reason. Record unknown usage as unknown. Never silently broaden access or switch to a paid provider.
- **Equivalence.** The two transports may differ only in framing, request ID, JSON-RPC ID, correlation ID and timings. Everything else must match (EXP-EVD-002, EXP-PLAT-005).
- **Events.** In integrated mode, publish versioned start, progress and terminal events. Use idempotent delivery and event-driven waits. Keep source, prompts and credentials out of routine telemetry. In standalone mode, emit structured results on stdout and diagnostics on stderr.

### Reason codes

Every failed or denied result has a reason with a stable, machine-readable code and a text for people. Clients act on the code only.

| Code | Meaning | Work started |
| --- | --- | --- |
| `unsupported` | Well formed, but this version does not offer it. The reason names the part: operation, target, depth, limits, destinations or version. | No |
| `invalid` | Malformed, such as a missing target, depth 0 or a correlation ID that is not a lowercase UUID | No |
| `not_permitted` | The only code of a `denied` result. The reason names the part: `path` if the request names a path outside the grant, or `destinations` if no permitted [destination](#destinations) can serve it. | No |
| `read_error`, `provider_error`, `internal_error` | Something failed after the request was accepted | Yes |

When no work started, zexplore read no file of the repository except its own settings, called no provider, and usage is zero. A code never changes its meaning, but new ones can be added. A client treats a code it does not know as an ordinary failure.

**`denied` always means that no work started.** zexplore decides it before that. It compares the text of a path with the grant and does not look for the path, so the answer is the same whether or not the path exists. Access and approved destinations are fixed at launch, so no permission can be withdrawn while a request runs. If a later version allows that, such a request ends as `failed` with a new code, and not as `denied`.

**With neither a terminal result nor a [terminal record](#request-ids-and-cancellation), the outcome is unknown.** The work may have run, and data may have been sent.

**Over MCP, the tool's input schema lists the operations and request versions that this server accepts.** MCP has no version for a tool's own request format, and [tells clients](https://modelcontextprotocol.io/specification/2026-07-28/basic) not to change their behaviour on the server's name or version (revision 2026-07-28, documented). A request outside that list still gets the ordinary failed result with `unsupported`, not a protocol error.

### Why an answer is partial

A partial answer lists every reason that applies. A reason with a list of files or sites gives the first ones and the total number in scope when the number is known. Some reasons also count places elsewhere in the grant, as specified below. The [completeness rules](design/graph-semantics.md#completeness) say when an answer may be complete. As with reason codes, new ones can be added.

| Code | Meaning |
| --- | --- |
| `several_symbols` | The name matches several symbols and the operation starts from one |
| `subject_not_found` | The operation starts from one symbol and no symbol in scope has the name. An empty answer is then unknown, never verified, because a misspelled name would read as "nobody uses this". The reason is left out if a file changed, a limit ended the work or the index could not be used, because the symbol may then exist. `definitions` and `search` never give this reason, and can return a verified empty answer. |
| `stale_files` | Files that changed since they were indexed, with a flag that says whether the path list is complete. It lists only files in the requested scope and the caller's grant. When the comparison is complete, `total` counts distinct changed paths before the list is cut, including added and deleted paths. A rename counts its old and new paths when both are in scope. The field is omitted if the comparison is incomplete or a later change invalidates it. If a file outside the requested scope changed, a use may have another target now. An answer about uses then includes this reason with the flag off and without naming that file or giving a total. The flag is also off if a file was found to have changed while answering, because the others are not compared again. An answer is never complete while its content state is `unknown`. If nothing else explains that, this reason has an empty list, the flag off and no total. |
| `unusable_index` | A file with the name of this caller's index is of another format version or is no index of a known one, so it was left as it is (EXP-RES-008). It gives the version found, or none if that is not known. Nothing was compared, so the answer is empty and unknown. |
| `skipped_files` | Files in scope that were not read or not indexed, for example because of their size. Submodules and links count too, and so does a name that Git records while only another spelling of it is on disk. For `search`, also text files that it cannot search: one over 16 MiB, one in UTF-16 or UTF-32 with a byte order mark, and one that is not UTF-8 if the text has characters outside ASCII. Also a path in the request that has no file, or that is a link or goes through one. It is named as the caller wrote it, without the link's target. If such a file lies inside the grant but outside the requested scope, a use may have another target than the index knows. An answer about uses then counts the file in `total` and does not name it. |
| `unsupported_files` | Files in scope that are neither in a supported language nor on the list of [data files](design/graph-semantics.md#data-files), such as a shell script. The reason says which of them contain the name, and how many do, do not, or were not searched, such as binary files. For a question about uses, any name that an import or export gave the symbol counts too. This looks for whole words as they are written, and for a name with characters outside ASCII also in its other Unicode spellings. It can miss a name that has an escape or is put together at run time, so the answer stays partial. If this is the only reason, nothing else is missing. |
| `parse_errors` | Files that were not parsed without errors |
| `unresolved_sites` | Sites that may reach the subject or define the name. That includes a `dispatch` site with an incomplete candidate list, evaluated code and an import by a computed name. For call queries this also covers open calls and implicit calls that the walk cannot follow. When expanding a symbol, `callees` lists the class name if construction may run repository code. `callers` lists the method name for Python `__x__` methods and TypeScript constructors. For impact and tests, also the names of [Python and TypeScript methods that can run without a written use](design/graph-semantics.md#dependencies-impact-and-relevant-tests). For a question about uses, also a place that writes the name and is not [accounted for](design/graph-semantics.md#written-places), such as a form of code that zexplore does not know, or a string that is only the name. If a question is limited to a folder and a file outside it may give the symbol another name, the definition is listed and not that file. |
| `unexpanded_macros` | Files whose macros were not expanded. A macro can define a name or use the symbol without the index knowing it. Every Rust file in scope counts, see below. |
| `outside_scope` | An intermediate caller could lead back into scope. Before the last step, a known call, a value use or a gap in coverage elsewhere in the grant makes the answer partial. For callees, each call to a certain or possible target elsewhere in the grant counts even at the last step. `sites` lists only calls in scope and is empty for callers. `total` counts known distinct sites and, for file-level gaps, distinct files. A gap with no known location can leave the count at zero. |
| `computed_load` | A module of the subject's language is loaded by a computed name, such as `import_module(x)`, and is not only read by written names. It may be any module, so it may pass on one that holds the subject. A load outside the requested scope counts too: the reason lists those in scope and counts all of them. The sites that it makes count are under `unresolved_sites`. |
| `computed_member` | The subject is a member of a class or an object, and a member is read or written by a computed name, such as `getattr(obj, key)` or `obj[key]`, so it may be the subject. Outside the requested scope only a read whose value is kept counts: the reason lists the places in scope and counts all of them. It is also given for a function that is used as a value, if a file in the requested scope takes a value out of an object by a computed name and keeps it, as in `sorted(xs, key=o[key])`. |
| `name_in_data_file` | A [data file](design/graph-semantics.md#data-files), such as `pyproject.toml`, contains the subject's name and may use it. The reason names the file. |
| `test_recognition` | Test collection can be configured. Only complete, empty impact with no suggestions and a start outside recognised test files allows a complete tests answer. |
| `limit_reached` | A limit ended the work. The reason names it. |
| `index_not_built` | A wall or byte limit stopped the update and zexplore verified that no usable generation exists. It accompanies `limit_reached` and gives `zexplore index` as the command to prepare the index. |

**What a reader can do about it.** Some reasons come from the code and stay until zexplore learns more about the language. Others say that something went wrong or was cut short, and may need attention:

| Reason | Where it comes from | What helps |
| --- | --- | --- |
| `several_symbols` | The question | Ask with the path of the symbol |
| `subject_not_found` | The question, often a misspelled name | Look for the name with `definitions` or `search` |
| `unresolved_sites` | The code | Read the places that it lists |
| `unexpanded_macros` | The code. Every answer about Rust symbols has it. | `search` finds a name that is written in a macro |
| `outside_scope` | The requested scope | Ask again with a wider scope or omit the scope |
| `test_recognition` | The runner may collect other tests | Check the runner configuration and the listed sites |
| `computed_load` | The code | Read the places that it lists |
| `computed_member` | The code | Read the places that it lists |
| `name_in_data_file` | The code | Read the files that it names |
| `unsupported_files` | The repository has files that zexplore cannot read as code | Read those that contain the name |
| `parse_errors` | A file is broken, or uses syntax that the parser does not know | **Look at the file** |
| `unusable_index` | Another version of zexplore, or another program, made the file where the index belongs | **Build an index**, which goes beside it and needs a location that can be written |
| `skipped_files` | A file could not be read, is too large, or is a link or submodule. Or the request names a path that is not there. | **Look at the paths** |
| `stale_files` | Files changed after they were indexed | **Update the index and ask again** |
| `limit_reached` | The request's own limit | **Ask again with a higher limit or a smaller scope** |
| `index_not_built` | The first index build stopped at a limit | **Run `zexplore index`**, then ask again |

The first seven are the normal case and no sign of a fault. A reader that does not know a reason treats it as one that may need attention.

**Without compiler data, zexplore does not call an answer about Rust symbols complete.** This is a property of the product. A procedural macro can write any name, and zexplore runs no project code to see what it wrote (EXP-PRIV-001). A [count of the macros](https://github.com/zestfuldevelopment/zexplore/tree/d936bbb87997f04c0f1f870847268d933ff7e985/spikes/macros) in the three pinned repositories with Rust files found such macros in each of them, so knowing which files use which macros would not make an answer about a whole repository complete (ZEXP-83). A text search needs no parser and can be complete. It finds the names that are written in a macro, and not those that a macro makes.

**A verified "none" is not proof that a symbol is unused.** Something can run a function without naming it: the language starts Rust's `main`, a test runner finds tests, and Python calls `__enter__` for a `with` block. Every verified empty answer to a question about who uses a symbol therefore has the note `not_proof_of_unused`. Its text claims only what the operation looked for, such as "No callers were found in scope. The symbol may still run." or "No references were found in scope. The symbol may still run." A symbol that is imported and never called has references and no callers. The note is on every such answer, because a list of special cases would miss some. It is not a reason for a partial answer.

### Reading a result

Every result has a `version`, a whole number that is now 1. That includes `denied` and `failed` results, and a result inside a terminal event or a terminal record. It is separate from the version of a request. The [sample results](samples/results/README.md) let a reader test the rules below.

**In doubt, take the weaker meaning:** never complete, never permitted and never "nothing happened".

| Unknown to the reader | What the reader does |
| --- | --- |
| Version, or none | Interprets nothing else. The outcome is unknown: work may have run, and data may have been sent. It says which version it found. |
| Field | Goes on, and keeps or shows the field if it can. The rest of the result is valid. |
| Status | Treats the outcome as unknown, whatever the other fields say |
| Reason code of a failure | Treats it as an ordinary failure. Work may have started, unless the status is `denied`. |
| Reason why an answer is partial | The answer stays partial. What it lists is valid. |
| Evidence class | Shows it as unknown, and treats it as weaker than every known class |
| Any other value, such as the kind of a symbol | Shows that value as unknown. An `empty` value it does not know means `unknown`. |

- **If parts of a result disagree, the weaker one counts.** With the status `complete` and a reason why the answer is partial, the answer is partial.
- **A symbol can be declared in several places,** such as a property with a getter and a setter. Its `name_at` and `citation` are its definition, and an answer is complete with them alone. `declarations` lists the further places, each with `name_at` and `citation`, in the order of their positions in the file, and is left out if there are none. The list is always whole: no limit cuts it, and its entries do not count towards `results`. A reader that does not know the list can ignore it.
- **A key that occurs twice in one object makes the result unreadable,** because JSON readers disagree about which one counts. The outcome is unknown.
- **What zexplore may add without a new version:** a field that a reader can ignore without taking the result for more than it is, a reason code, a reason why an answer is partial, an evidence class, a note, or a kind of symbol or use. Anything else needs a new version, such as a new status or another meaning for something that exists.
- **Not stable before ZE-M2.** Until the CLI and MCP return results, names can change while the version stays 1.

### Request IDs and cancellation

zexplore creates its own request ID in every mode (EXP-API-002). It identifies one request, including its terminal record. A caller may add a correlation ID, written as a lowercase UUID. zexplore echoes it on every event and result and does nothing else with it: two requests with the same correlation ID are two requests. A malformed one is refused before any work starts, and the error does not repeat the value.

Over MCP both IDs also travel in `_meta`, under names that other products can rely on:

| Key | Where | Value |
| --- | --- | --- |
| `dev.zestful.zexplore/correlation-id` | `_meta` of the `tools/call` request | The caller's correlation ID |
| `dev.zestful.zexplore/request-id` | `_meta` of the result | zexplore's request ID, the same as in the result body |

The `correlation_id` field stays, and the CLI uses only that. An MCP caller can use the key, the field or both. If both are present and differ, the request is `invalid`. It is refused before any work starts, and the error repeats neither value.

zexplore returns the correlation ID in one place, the `correlation_id` field of the result body, whichever way the caller sent it. It is not in the result's `_meta`. A refused request still gets a request ID in both places, but if its correlation ID was malformed or conflicting, the result has no correlation ID.

#### Standalone query

Run `zexplore query [--root DIR] [--index-dir DIR] [--max-results N] [--max-wall-ms N]` with one UTF-8 JSON request of at most 1 MiB on stdin. Close stdin after the request. If stdin stays open until the launch deadline, zexplore emits `request_input_timeout` and exits 2 before checking any repository or index. Place flags after `query`. The working directory is the default root. Give the top directory of one Git worktree. zexplore does not look for it in parent directories. To pass a relative path whose first component starts with `--`, write it as `./--name`.

The default index directory is in the user's cache, keyed by the canonical worktree root. For a linked Git worktree this means its own root, even when Git data is shared. Use `--index-dir` to choose a directory outside the worktree. zexplore creates a missing directory with private permissions where the operating system supports them. A path within the worktree or a regular file is a launch error. At a read-only location, an existing compatible index can still answer. If no index there can be used, the result is partial with `unusable_index` and the format version if found.

The order is part of the contract (EXP-API-001):

1. Check the command and flags. A usage error emits a diagnostic and exits 2.
2. Read stdin. Decide `invalid`, `unsupported` or `denied` from the request and the launch grant before inspecting the worktree or index. A refusal emits start and terminal events and one result with zero usage.
3. Check the root and the index location for an accepted request. A bad location emits a diagnostic and exits 2, with no start event or result.
4. Emit start and begin the query. If Git locates the worktree but cannot read its Git index, the request fails with `read_error`.

Stdout carries one result as one JSON line. Stderr carries one JSON object per line. Every stderr object includes `version: 1` and an `event` name. A reader ignores unknown event names.

| Event | Fields |
| --- | --- |
| `start` | `request_id` and `correlation_id` when valid and supplied |
| `terminal` | The same IDs and the `status` from the stdout result |
| `diagnostic` | A `code` and possibly numbers or fixed words, with no text from the repository, Git or the request. `launch_wall_limit` says that the launch deadline ended an accepted request. The result still gives `limit_reached` with `wall_ms`. `index_not_built` says a wall-time or byte limit stopped the update before it published the first usable generation. |

Use the stdout result as the outcome. Exit 0 means complete or partial, 1 means failed or denied, 2 means a usage or launch error, and 3 means the result could not be written. When a result is present, exit 130 means an interrupt stopped an accepted request. The result has `cancelled` status and measured usage. On Linux and macOS, either SIGINT or SIGTERM requests cancellation. A second signal exits immediately with 128 plus the signal number, and the caller may receive no result. Any other exit code leaves the request outcome unknown.

The CLI launch clock starts at process entry. The trusted launch limit defaults to 60,000 ms. A request's own `wall_ms` starts at acceptance. The earlier deadline applies through the update and answer, with a tie going to the launch deadline. When the launch limit ends the work, raise `--max-wall-ms` or prepare the same worktree and cache first with `zexplore index`. The byte limit counts every byte zexplore reads directly from regular worktree files, including source, data and settings. Each repeat read counts. A `bytes_read` limit of zero permits no regular worktree file bytes. If the query needs any, it stops with zero bytes read and a `bytes_read` limit reason. Git reads, Git metadata and index database access are outside that count.

#### Standalone index

Run `zexplore index [--root DIR] [--index-dir DIR] [--max-wall-ms N] [--max-bytes-read N]` to prepare the whole worktree for queries. The command takes no stdin. It uses the same Git worktree and cache location as `query`. The launch deadline starts at process entry and defaults to 600,000 ms. `--max-wall-ms` sets a positive limit. `--max-bytes-read` caps direct regular worktree file reads and accepts zero. With no byte flag there is no byte cap.

The command writes one JSON result on stdout with `version`, `operation: "index"`, `request_id`, `status`, `generation`, and `usage`. Stderr uses the same start, terminal and diagnostic events as query. A complete result has `outcome: "updated"` when the command publishes a generation or `outcome: "unchanged"` when the existing one is current. Refreshing persisted file check records can publish a generation with the same snapshot. The `snapshot` identifies the indexed worktree in the query result format. Its `files` object counts `indexed`, `skipped` and `with_parse_errors`. A parsed file with errors counts as indexed and contributes to the parse-error count. Skipped files and parse errors leave a published generation usable. Use a query to identify the paths that matter to the question.

A time or byte limit gives `partial` and a `reason` with `code: "limit_reached"` and the name of the limit. A stop while waiting for a lock adds `phase: "lock"` to that reason. A failure gives `failed` with a safe `failure` record. An interrupt gives `cancelled`. In each case `generation` identifies the finished generation still available, or is null when none can be verified. A stop before publication preserves any previous finished generation. The next attempt starts from that generation, or from the beginning for a first build. It does not resume unpublished work. A wall stop emits `launch_wall_limit`. A limit that prevents a first usable generation emits `index_not_built`.

Exit 0 means the index is current, including an unchanged generation. `index` exits 1 after a limit or a build failure. A partial `query` answers with exit 0. Usage and location errors exit 2, output failures exit 3, and a handled interrupt exits 130.

#### MCP transport

The [MCP specification](https://modelcontextprotocol.io/specification/2026-07-28/basic/utilities/cancellation) (revision 2026-07-28, documented) limits what a stdio server can send:

| Situation | CLI | MCP over stdio |
| --- | --- | --- |
| Return the request ID early | In the start event | In a progress message, but only if the client supplied a progress token. Otherwise with the result. |
| Cancel | Interrupt the process | The client sends `notifications/cancelled` with its own JSON-RPC ID, so it does not need the zexplore ID. |
| Report a cancelled outcome | In the terminal event | The server [must not send anything more](https://modelcontextprotocol.io/specification/2026-07-28/basic/transports/stdio#cancellation) for that call. The outcome goes to the terminal record. |

The MCP server keeps one terminal record per request while it runs, up to a fixed number (EXP-RES-004). For a cancelled call that record is the one terminal result EXP-RES-002 requires. A tool lists them, newest first. Each record has the status, the reason, usage, the zexplore ID, any correlation ID, and **the JSON-RPC ID of the client's own call**. That last ID lets a client match a cancelled call even when it never saw a zexplore ID. It means something only inside that connection, and a stdio server has one connection. The correlation ID is never a lookup key. Records hold no source or prompts.

- **Retention.** Keep the last 1,000 finished requests. Running ones are never dropped. The list says how many records were dropped.
- **No record.** If a call is not listed and records were dropped, or the server was killed, its outcome and usage are unknown. Never read a missing record as "nothing happened".
- **Repeated JSON-RPC ID.** If a client reuses one, list every match and leave the choice to the client. `1` and `"1"` are two IDs.
- **Waiting for a record.** After a cancel no message says that the record is ready. So the tool that lists the records can also wait, and a client does not have to ask again and again. The client gives the JSON-RPC ID of its own call and how long to wait. The tool answers when that call has ended or the time is up, and says which.
  - Without a time it lists the records and returns at once.
  - It publishes the longest wait. A longer one is `invalid`.
  - An ID it does not know gets an answer at once: no record, outcome unknown.
  - If the ID was reused, it waits until every match has ended.
  - A wait blocks no other call, does no work and spends no budget. Cancelling it leaves the other call alone.
  - Calls to this tool get no record of their own.
- **Before the server exits.** The records go with it. A client that wants one asks before it closes the server's input.

MCP tasks would cover this too, but they are an optional extension. Do not depend on them.

**A request never outlives its process.** When the zexplore process that answers a request has ended, for whatever reason, the request does no further work and starts no provider call. This lets a caller that saw the process end say that zexplore's work has ended, also without a result.

- **What may still finish:** a `git` command that only reads. A provider or a local model server may also finish, and charge for, a call that was already sent. Without a record, the usage is therefore unknown.
- **From ZE-M4,** a background refresh never works for a request.
- **Only the process that answers counts.** The end of a wrapper around it proves nothing.

### Limits

| Limit | Unit | From |
| --- | --- | --- |
| `results` | Returned symbols, sites or matches. For references and callers, count the subject, each returned caller and each returned site separately. | ZE-M2 |
| `bytes_read` | Bytes of regular worktree files read by zexplore, including repeated reads | ZE-M2 |
| `wall_ms` | Milliseconds from acceptance to the terminal record | ZE-M2 |
| `input_tokens`, `output_tokens` | Provider tokens, summed over every call in the request. [All input counts](#provider-calls-and-usage), also what comes from a cache. | ZE-M3 |
| `result_tokens` | Tokens in the answer returned to the caller, counted with a named tokenizer | ZE-M3 |
| `reads`, `calls` | Follow-up reads and provider calls | ZE-M3 |

"From" is when the CLI and MCP accept the limit. Before that it is `unsupported`, because a caller must not believe that a limit applies when it does not. The query engine applies `results` and `wall_ms` from ZE-M1, so a test can pass them to it before then.

The effective limit is the smaller of the launch limit and the request limit. Every limit is hard. Before each provider call, reserve the most it could use. If the remaining limit cannot cover that, or the provider gives no upper bound, do not make the call (EXP-COST-005).

The first cause recorded ends the request. If several are pending at the same check, take them in this order: failed, cancelled, `wall_ms`, `input_tokens`, `output_tokens`, `calls`, `reads`, `bytes_read`, `result_tokens`, `results`.

**Reservations.** Every attempt is its own provider call with its own reservation, and that includes a retry. zexplore makes any retries itself, so a client library must not add hidden ones. When usage arrives, the measured amount replaces the reservation. If a call ends without usage, its whole reservation stays spent. The same holds for each total that its usage leaves unknown, until a measured value arrives. A missing figure never frees any of the limit.

**Late replies.** The terminal result is written once and its status and reason never change. A call still in flight at that moment is listed with usage `missing` and its reservation as the upper bound, so the first reader sees an unknown total with a limit and not a low number. If the reply arrives later, discard its content. The MCP server fills in the usage on the existing record and marks when it did. That is not a second terminal result. A CLI process has already exited, so there the usage stays missing.

#### Provider calls and usage

**zexplore numbers its own provider calls,** 1, 2, 3 and so on within a request. A call gets its number when its reservation is made, before anything is sent. Every reserved call is listed in the result.

- **A retry is a new call** and gets a new number.
- **A reserved call that was never sent is recorded as not sent.** So a gap in the numbers always means that a record is missing.
- **The provider's own request ID is still recorded** wherever the provider gives one (EXP-COST-006). The number does not replace it, because only the provider's ID can be compared with the provider's records.

**All input counts towards `input_tokens`:** input that no cache was used for, input read from a cache and input written to a cache. This is the total input of the [evaluation protocol](evaluation/protocol.md#42-frontier-input-tokens).

- **Go by the meaning and not by the provider's field name.** Claude's `input_tokens` leaves cached tokens out, and Codex's includes them.
- **The usage lists the three parts separately.** A part that the provider does not give is missing, not zero. The total stays known only if it can be had without that part, as when the provider gives the total itself.

### Destinations

A destination is a provider that receives data from the request. From ZE-M3 a request can name the ones it permits, in a field called `destinations` (EXP-PRIV-005). Before that, a request with this field is `unsupported`, also when the list is empty, because a caller must not believe that the list was checked.

| `destinations` | Meaning |
| --- | --- |
| A list | Only these, and only if the launcher approved them too. A request can narrow the approval and never widen it. |
| An empty list | None. A structured request still works, because it needs no provider. |
| Missing | Only the launcher's approval applied. The result says that the request set no limit. |

- **Missing does not mean checked.** zexplore sees one request, not the caller's whole session. Without a list, nobody has checked whether the caller's content may go to that provider. An integrating product treats this as "not enforced".
- **Refusal.** If no permitted destination can serve the request, its status is `denied` with the reason `not_permitted`. No work started and nothing was sent.
- **Failure halfway.** If a permitted provider fails after a call, data has already gone to it. zexplore does not move to one that is not permitted. It returns a partial or failed result.
- **In the result.** Name every destination that received data, also when the call failed.
- **A model on the same machine is a destination too**, because it receives data from the request. **Open until ZE-M3:** how it is named and approved.

### Snapshot identity

Every result from an index names the bytes that were indexed (EXP-FRESH-005): a snapshot digest with its rule name, a configuration digest, whether the authorized scope has uncommitted changes, and its [content state](#content-state). A caller granted the whole repository also gets the base revision, its Git tree ID and the Git object format. The configuration digest covers parser versions, launch settings including the [grant](#one-index-for-each-grant), and the configuration and ignore files inside the grant. Files outside the grant are not read for this, so the launcher supplies any ignore rules that live there. A local generation number never appears in a citation.

The merged [tree digest](design/graph-semantics.md#what-the-tree-digest-covers) covers pinned commits and fixtures. A working tree uses a second rule, `zexplore-worktree-1`. It is SHA-256 over the line `zexplore-worktree-1\n`, then one line per entry sorted by the UTF-8 bytes of the path:

| Entry | Line |
| --- | --- |
| Regular file that is tracked, or untracked and not ignored | `file <SHA-256 of the bytes on disk>  <path>\n` |
| Symlink or junction | `link <SHA-256 of the target text>  <path>\n`. It is not followed. |
| Submodule | `submodule <checked-out commit>  <path>\n`. Its files are not indexed as part of this repository, and the result says so. |
| File that could not be read | `unread -  <path>\n`. The answer is partial. |

- **Bytes on disk, not Git blobs.** Line ranges must match the bytes that were indexed (EXP-PLAT-003). LF and CRLF checkouts of one commit therefore have different digests.
- **Only the authorized scope counts.** A digest of the whole tree would change when a withheld file changes, and so reveal it (EXP-ISO-001).
- **The base revision, tree ID and object format are for callers granted the whole repository.** A commit that touches only withheld files still changes the first two, so they would reveal activity there. Under a path-limited grant all three are absent, and the scoped digest identifies the snapshot instead. This depends only on the grant, never on whether anything is actually hidden. A request that narrows its own scope under a full grant still gets all three.
- **Not covered:** file modes, empty directories and ignored files. Paths that are not UTF-8 or contain a newline are not supported and are reported as skipped.
- **Comparing products.** Two digests can be compared only if their rule names and scopes match. Otherwise the answer is "cannot tell", never "different". A tool that runs code may need file modes and can keep its own rule. Under a full grant, two products can compare Git tree IDs instead, if the object formats match and both report `exact_commit` **for the whole repository**. The tree ID always describes the whole commit, so a request with a narrower scope can be `exact_commit` while files outside that scope differ. Equal IDs then mean that the committed trees match. **Unequal IDs do not prove that any file's bytes differ**, because a change of file mode alone changes the ID.

#### Content state

This says what was on disk in the authorized scope, not only what was indexed. File modes are not compared.

| State | Meaning |
| --- | --- |
| `exact_commit` | Every file in scope was checked against the base commit. The bytes match, and nothing is missing or added. |
| `commit_plus_changes` | Something differs from the base commit |
| `not_git` | The files do not come from a Git repository |
| `unknown` | The check was not made, did not finish, or met a submodule or a file it could not read |

An ignored file in scope rules out `exact_commit`, and so does a checkout that converted line endings. The state can therefore be `commit_plus_changes` while the uncommitted-changes flag is false, because that flag follows Git and leaves both out.

#### Does the index still match?

A `status` request returns the identity of the index without running a query or updating the index. The caller can also ask it to compare the index with the current files in scope and the current configuration (EXP-FRESH-007).

| `index_check` | Meaning |
| --- | --- |
| `match` | The bytes of every file in scope were compared. None differs, was added or is missing, and the configuration is the same. |
| `differ` | A difference was found. The answer says whether in the files, the configuration or both. |
| `not_checked` | The caller did not ask, there is no index, or the check could not finish and found no difference. |

- **Not the content state.** The content state compares the files with the Git commit. This check compares them with the index. Without the check, the content state is `unknown`.
- **One generation.** The answer, the snapshot digest and the configuration digest describe the same generation and the same scope. With no index there is no digest.
- **What counts as a file.** Every entry of the digest rule above. A submodule counts by its checked-out commit only.
- **Bytes, not times.** An edit can keep a file's size and modification time, so neither proves a match. A file that cannot be read, or changes while it is read, rules out `match`.
- **"Differ" names what was found.** The check may stop at the first difference. If it names only the configuration, the files may differ too, and the other way round. The answer never says that the side it did not finish matches.
- **Not one moment.** Each file is compared when it is read, and it can change right after. Ask again before each use and do not store the answer. A query may update the index first, so `differ` does not mean that its result will be stale.
- **It can be slow.** It reads every file in scope. This is not measured yet.
- **Grant.** Only files inside the grant and the requested scope are read, and the answer says nothing about others.

#### What an update costs

After an edit, only the changed files are parsed (EXP-PERF-002). The references of all files are then resolved again.

The update also keeps where each code file writes each name, and what exports by default. A question about references, callers or callees still reads and hashes the files it searches, so it sees a change made while it runs, but it parses none that is as indexed (EXP-PERF-001). A name is stored there as 6 bytes of its digest, and a question checks the bytes at each place, so two names that share them change no answer.

- **Threads for resolving.** One fewer than the cores that the process may use, at most four. zexplore runs beside agents and builds, so on a machine with two cores it uses one thread and leaves the other core free. The number of threads changes the time and never the result (EXP-DET-001).
- **The cost of one thread.** Where the resolver has one thread, it is slower than it was before threads. One edit in django took 8.8 to 8.9 s against 7.8 to 7.9 s, 12 to 13% more, and one in vue-core 0.89 s against 0.84 s. With four threads the django edit took 2.1 to 2.2 s against 4.3 to 4.6 s. It is the price of the time saved where there are several cores. Observed on Linux ARM64 on 2026-12-25, release builds of ba87ee8 against 4cc252b on a shared machine, medians of three runs of five edits. The one-thread runs were pinned to two of the slower cores, and the four-thread runs were not pinned.
- **Memory.** Each thread needs some of its own. In django, with 2,943 files, one edit had a peak of 827 MiB with four threads and 707 MiB with one. Observed on Linux ARM64 on 2026-12-23, one run each. The run with one thread was the version before threads.
- **Limits of one lookup.** To find what a name means, the resolver follows imports and supertypes for at most 64 steps in a row, and 20,000 in all. A use whose lookup meets a limit is an unresolved site, and never counts as outside the snapshot (EXP-COV-002). What the lookup did find is only a candidate, because what was cut off may be what is meant (EXP-COV-003). The same holds if a limit hides what a subtype has under the name, what a class last binds to it, or what a method overrides. What the lookups of other files found makes no difference.

### Settings

Values come from built-in defaults, the user's settings, the repository's settings, launch flags and the request. The first two rules below are the documented behaviour (EXP-CFG-004). A pull request that changes the behaviour changes them too.

- **Ordinary defaults.** The last source in that list that sets a value wins. A default depth is an example.
- **Limits.** Access, approved destinations and budget combine to the strictest of the sources that were read (EXP-CFG-002). For paths and destinations that is what all of them allow, which can be nothing. A built-in value applies when neither the user nor the launch sets one. They can raise it, and a repository cannot. A launch flag that exceeds a limit in the user's settings is refused. A request that asks for more than the launch limit gets the launch limit, and the result says so. A request that names a path outside the grant is `denied`, also if its other paths are inside.
- **Repository settings are untrusted.** They can replace ordinary defaults, but they can only narrow limits. They are read only if they lie inside the grant. Otherwise zexplore behaves as if the file did not exist.
- **Paths in a request** are relative to the repository, use `/`, and are compared with the grant as text. A path is `invalid` if it is empty or absolute, or has a part `.`, `..` or `.git`. It is refused and not resolved.
- **Links are never followed,** wherever they lead, so nothing outside the grant is read through one. If a requested path is a link or goes through one, the answer is partial with `skipped_files`. That names the requested path and never the link's target.
- **If you launch zexplore with a grant for part of a repository, set any limit you depend on yourself**, with a launch flag or in the user's settings. A stricter limit in a repository settings file outside the grant does not apply, and zexplore does not say so, because that would reveal the file.
- **Source of a value.** zexplore names the kind of source that set each value in effect, such as "user settings" (EXP-CFG-003). If several sources shaped a limit, it names each kind, without the values that were overruled. The user's file normally lies outside the grant, so its path is never given, and nothing in it except values in effect and its format version.
- **Version.** Every stored settings file carries a format version. If it is missing or unknown, zexplore refuses to run and changes nothing (EXP-CFG-001). It does not fall back to defaults, because that could drop a limit the user had set. The refusal names the source, and gives the path only if the file is inside the grant.
- **Turning repository settings off.** A cloned repository could otherwise stop zexplore with an unknown version. The user can launch with repository settings turned off. The user's own limits still apply, and every result says that repository settings were turned off, whether or not such a file exists. Neither the repository nor a request can turn them off.

### One index for each grant

An index is built only from the files in one grant (EXP-ISO-001). Filtering a wider index would not be enough. The resolver would have used the hidden files too, so a visible call to a hidden function would have a known target. In a repository that never contained the hidden file it has none.

- **The grant, not the request.** The index follows the grant: what the launch and all [settings that limit access](#settings) allow together. If one of them changes, the grant changes too. A request that narrows its scope uses the same index, because its caller may see the rest.
- **Same grant, same index.** The grant is part of the [digest in the file name](#index-format-version), in one fixed form: the paths sorted, without any that lie inside another granted path. Two ways of writing a grant therefore share one index. Paths are compared as text, so `src` and `Src` are two grants, even where the disk treats them as one.
- **Never a wider one.** If there is no index for this grant, build it or use the [fallback](#local-code-graph-and-model-routing), which reads files inside the grant only. Never open the index of a wider grant and filter it. The query engine refuses an index whose name does not fit the caller's grant and the launcher's ignore rules, and its error names neither. It still checks every path against the grant, as a second line of defence.
- **When the old index may go on serving.** After a change of the grant or of the launcher's ignore rules it never does, whether the change narrows or widens them. Build the new index or use the fallback. After a change of parser version, or of a launch setting that does not decide which files are read, it may serve until the new one commits, but only if each claim names the producer and version that made it (EXP-ACC-006). **ZE-M1 does not store these, so no old index serves yet:** after an update of zexplore there is no index until the new one is built. Until then an answer is never complete, and the fallback search comes with ZE-M2. EXP-ISO-001 asks for the old index to serve and stays open on this point. An ignore file inside the grant is different: it is not an access limit, and an edit of it is an ordinary update.
- **No hints.** An index file is named by its digest. The name shows no path and does not say that it belongs to a grant. zexplore never tells a caller with a limited grant about other indexes. The rules for [`status`](#index-format-version) and [cleanup](#cleaning-up-old-indexes) stay as they are.
- **The files themselves are not protected.** Whoever can read the directory that holds the indexes can open each of them. Give a sandboxed caller only an [export](decisions/0001-index-storage.md#snapshot-and-file-identity) of the index for its own grant.
- **Removing old files.** ZE-M1 removes no index by itself. A later version may remove one of its own format, but only if it was built for the same grant and the same ignore rules from the launcher. Each index therefore records a digest of these two. The same digest shows whether an old index was built for the same access.
- **The price.** Every different grant costs its own build time and disk space. An index that nobody needs any more stays until the user removes it with the cleanup command (EXP-RES-007).

### Index format version

**Two digests.** An index has one for its file name and one for its answers:

| Digest | Covers | When it changes |
| --- | --- | --- |
| In the file name | What makes an index unusable as a whole: parser versions, launch settings and the grant | zexplore uses another index |
| The configuration digest in an answer | All of that, and the contents of the configuration and ignore files inside the grant, such as `.gitignore` and `tsconfig.json`. It is stored with each generation. | An ordinary update of the same index. Unchanged files are not parsed again. The updater resolves again whatever the change can reach, and everything if it cannot tell. |

**Not in the configuration digest:** `.git/info/exclude`, Git's `core.ignorecase`, and an ignore file that is itself ignored. If a change to one of them adds or removes an indexed file, the snapshot digest shows it. If not, no digest shows the change.

Until that update, the edited file is stale. Every answer whose scope contains it is partial and names it. If the request leaves that file out of its scope, it depends on the question:

- **An answer about uses is partial.** The change can give a use in an unchanged file another target. The reason is `stale_files` with an incomplete list, and the file is not named.
- **`definitions` and `search` depend only on the files in scope.** An edited ignore file can add or remove such a file, also from outside the scope. The answer is then partial and names the file that was added or removed. If nothing in scope changed, the answer can be complete.

Another version of zexplore may be using an index in the same directory, so a version that cannot read an index leaves it alone (EXP-RES-008). A first release without this rule could not be fixed later, because the older program is the one that has to refuse.

- Check the version before any write. If it is missing, unknown or different, leave every byte unchanged and build a separate index beside it. Never overwrite, migrate or delete the other one, unless the user removes it with the [cleanup command](#cleaning-up-old-indexes). An empty file under zexplore's own name is not an index. It is a build that was interrupted, and it may be filled. A file that is not empty and has no version is left alone, even if an interrupted build made it.
- If nothing can be built, for example in a read-only sandbox, report the index as unusable and give the version found. The [fallback](#local-code-graph-and-model-routing) then applies, and the answer is never a verified empty one.
- **These files stay until the user removes them, and they take disk space.** To a caller granted the whole repository, `status` lists each one that belongs to this repository with its format version, its size and all of its files, including any `-wal`, `-shm` and `-journal` companions, so that none is left behind. Other callers get no names, count or sizes, because those hint at how much is hidden. The cleanup command removes them when the user asks.

**Accepted by the project owner on 2026-12-22:** the [storage record](decisions/0001-index-storage.md#format-version) says where the version is stored and how files are named.

### Cleaning up old indexes

**zexplore cannot always know whether another version still uses an index.** A lock shows a process that has it open now. Nothing shows a version that will open it again tomorrow, or a reader of an exported copy. Whether a lock is visible from a sandbox with its own kernel is unknown.

- **Lock file, from ZE-M1 (EXP-RES-006).** Each index has an empty lock file beside it, created before the index. Every version takes a shared lock on it before opening the index and holds it until the index is closed. It checks that the index exists only after it has the lock, because cleanup may have removed it in the meantime. The first release must do this, because a later version cannot detect one that does not.
- **Without a lock.** An exported copy has no lock file. An index in a read-only location may lack one, and zexplore then opens it anyway and creates nothing. Nobody can see that such a file is in use.
- **Last use.** The lock file's modification time says when the index was last used, updated at most once a day. It is only a hint. A read-only consumer cannot update it and clocks change, so an old time never proves that an index is unused.
- **Cleanup command, from ZE-M2 (EXP-RES-007).** It lists this repository's leftover indexes with path, version, size, last use and companion files. It removes them only after the user confirms. It needs a grant for the whole repository, because the list hints at hidden content.
- **What it removes.** Only an index that carries zexplore's marker and has a lock file, and only while the command holds the exclusive lock. With both, a missing or unknown version does not prevent it, because the user has confirmed. It does not wait for that lock: if it cannot have it, the index is in use and stays. Such an index can stay for as long as processes keep opening it: in a test on Windows with three that did so without end, one try got the lock in at most 3 of 40 cases. It never creates a missing lock file, because a reader that opened the index without one would then look absent.
- **What it refuses.** Everything else stays, with the reason: no lock file, no marker or an exported copy. The user can delete such a file outside zexplore, and has to know that nobody uses it.
- **Order.** With the exclusive lock held, rename the main file from `X` to `X.removing`. Sync the directory where the system allows it. Remove `X-wal`, `X-shm` and `X-journal`, then `X.removing`, and keep the empty lock file. The rename is one step, so a removal that is killed leaves a whole index or none. Removing `X-wal` first could leave a main file that opens and shows an older generation. **This order does not protect readers. Only the lock does.**
- **After an interruption.** The next run lists the unfinished removal and continues only after the user confirms again. It takes the exclusive lock, checks zexplore's marker in `X.removing` and goes on from the directory sync. If `X` exists too, it changes neither and reports both. Companions without a `.removing` file stay and are listed.
- **What ZE-M1 needs.** A version without the command finds no index at `X`, so it needs to know only one rule: a build uses no name that has companions or a `.removing` file.
- **Unknown.** Power loss is not tested, and neither is whether Windows can sync a directory this way.
- **Who can start it.** Never a repository's settings or an MCP request. An agent that can run shell commands can run this one too, and zexplore cannot tell it from the user.
- **No automatic cleanup of other versions' files.** A wrong removal costs a rebuild, and compiler data must be imported again. A read-only consumer cannot rebuild at all. The lock and the time of last use keep this possible later, as a setting that is off by default. zexplore's removal of old files in its own format takes the same exclusive lock, and leaves [indexes for other grants](#one-index-for-each-grant) alone.

## Local code graph and model routing

Build a reusable index of definitions, references, imports, calls and test relationships. For a question about callers, return matching edges and cited source ranges directly. For a question about behaviour, use the graph to select bounded source excerpts before asking a model. Give every edge an [evidence class](design/graph-semantics.md#evidence-classes-for-tools) and disclose incomplete coverage, so a missing edge cannot silently become a claim that there are no callers.

- **Storage.** Evaluate a Rust indexer with Tree-sitter, imported SCIP data and embedded SQLite behind the Rust CLI and MCP interface. Keep storage replaceable. The local path must work without a cloud account or model key. A prepared index must also open from a read-only location (EXP-PLAT-006). **Accepted by the project owner on 2026-12-22:** SQLite, in the [storage record](decisions/0001-index-storage.md), and Tree-sitter with imported SCIP data, in the [parser report](evaluation/tree-sitter-scip.md).
- **Compiler data.** Producing SCIP data can run project code, such as build scripts and macros. zexplore therefore only reads a file the user supplies and never runs a producer (EXP-PRIV-004). The user runs the producer, outside zexplore, and accepts what it executes. Data that does not state its inputs, or was made from another snapshot or configuration, cannot confirm an edge.
- **Freshness.** From ZE-M1, index the current bytes of the one active worktree, including uncommitted changes (EXP-FRESH-004). Check for changes before each query. Update first if few files changed. Otherwise return a partial result with a list of the stale files in scope and a flag that says whether the list is complete. It is incomplete when there is no index to compare with, or when the check stopped at a limit. A short or empty list then proves nothing about the other files. A check that stops at `wall_ms` has no list of what is there, so the answer also has `limit_reached` and no snapshot. An index that is there and cannot be used is reported as `unusable_index` in place of the list, with the version found. An answer speaks of the moment of its check, and a change after it shows only in the next answer. The `query` command updates the index first. If that wrote nothing, its check is the answer's check for the whole grant, and it is taken only when the index is still the generation it was made against and at most a quarter of a second has passed. Otherwise the files are checked again. A narrowed scope is always checked again, and cited files are compared by digest when they are cited.
- **Finding changed files.** An unchanged size, time and file ID do not prove unchanged bytes. A program can put the time of the last write back, and a write through a memory mapping can leave all of them as they were. Such an edit must not pass as current (EXP-FRESH-004). So a file is taken as unchanged without reading it only where tests show that every such edit is found. That is a filesystem that Linux reports as `ext4`, and there the time of the last change must also be the same and must have been over 2 seconds old when the file was read. In every other case each check reads every file: other Linux filesystems such as XFS, Btrfs and tmpfs, network and overlay filesystems, an unknown type, macOS and Windows. That takes longer and misses none of these edits. Another filesystem can join `ext4` once the same tests pass on it.
- **What the check writes.** Before zexplore reads a file on Linux, it asks the kernel to write that file's unsaved pages to the disk. Otherwise a program with an open memory mapping could change the file again without a new time. This changes no byte of the file and only does early what the kernel does anyway. A file that is taken as unchanged is not read, so nothing is written for it. After a large checkout or build the first check writes the files in scope that the kernel had not yet written.
- **What another process can use again.** The result of a check can be saved and used until the machine restarts. After a crash a file can have new bytes and its old time, so everything is read once after a restart.
- **Git's settings run nothing.** A repository can name commands in its own settings, such as a file monitor or a clean filter. zexplore turns the monitor off, never asks Git to compare file contents and never runs a filter. If a file that has a filter differs from the commit, `uncommitted_changes` is `null`.
- **Sharing.** From ZE-M4, share immutable base indexes by repository, revision and indexer configuration, which includes the grant. Apply a private overlay for changed, new and deleted files in each worktree. Include the overlay identity in citations and cache keys.
- **Fallback.** When the index is missing, locked or stale, a bounded search of the current bytes may answer instead (EXP-FRESH-006). If it does not, the partial result gives the reason and the same stale list and flag. It is a separate result that gives the digest of each file it cites, because it does not read the whole scope. It reports text matches and claims no graph edges, and an empty one is always unknown.
- **Access.** Scope queries and cached results to the caller's authorized repositories and paths before traversal. Prevent cross-project disclosure through edge labels, counts and snippets. Never publish private overlays to the shared index.
- **Comparison.** Measure [CodeGraph](https://github.com/colbymchenry/codegraph), which runs locally over MCP, as the external graph baseline. Compare [SpannerCG](https://github.com/cloudspannerecosystem/spannercg), which derives from CodeGraph, from its source and documentation only. The project owner decided on 2026-12-22 not to run it. The [protocol](evaluation/protocol.md#2-arms) gives the reason. [Google's benchmark](https://cloud.google.com/blog/products/databases/cut-ai-coding-agent-token-costs-with-code-graphs-on-spanner) reports best-case savings. Our median target requires independent measurement. The [report on both tools](evaluation/spannercg-codegraph.md) recommends building on neither.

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

Measured runs are staged. So far the project owner has approved only the closed-book screen and the pilot. The 288-run baseline and every later stage need a new decision, based on the pilot's measured usage. The [staged plan](evaluation/protocol.md#10-staged-plan) holds the limits.
