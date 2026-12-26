# ZEXP-189 stdio MCP fixtures

These expectations were written from the source files and the [request contract](../../../../../docs/architecture.md#request-ids-and-cancellation). The six EXP methods remain pending until the real transports have been checked on all four hosts.

## Evidence and request parsing

For EXP-EVD-002, EXP-API-001 and EXP-PLAT-005, reuse the [CLI fixture](../cli-contract/README.md) and its independently written answers. Run every applicable request row through both transports. The names in `reuse_cli_cases` mark the primary comparison cases. The failure after acceptance uses a damaged Git index. The limit case uses a fresh cache and a zero-byte budget. Embed valid JSON request objects in MCP arguments verbatim, including duplicate request keys and unknown fields. Use a malformed outer JSON-RPC message to test transport framing separately.

Copy `worktree/parser.py` into a second fresh Git worktree. The written callers are `read_label` for `parse_label` and `read_labels` for `parse_labels`. At line 14, Python selects the callee from a runtime name. A reference answer for `parse_label` has one written site, at line 8, and remains partial with `unresolved_sites` because of the runtime dispatch. Neither the call on line 11 nor the call on line 14 is a confirmed reference to `parse_label`. The literal prefix query returns lines 1 and 4 in that order. A literal absent from this fixture gives a verified empty result.

Compare the CLI, Claude Code and Codex with those expectations. Also compare the full structured payloads after excluding framing, the zexplore and JSON-RPC IDs, correlation IDs and timings. Preserve result order, coverage, reasons, usage bytes, snapshot identity and citation spans. Repeat the pinned corpus from different absolute roots. Record which of the two result content fields each agent presents. Verify that the schema and description track the shared parser’s supported versions and operations. Refusals must read no source, start no index work, contact no provider and have zero usage.

## Stdio and terminal records

For EXP-API-002, use an independent wire client for `request_id_cases`. Substitute two distinct lowercase UUIDs for `corr-a` and `corr-b`. In a successful result, the zexplore ID is in the body and result `_meta`. If a progress token was supplied, the early progress must carry that same ID and token. A correlation ID appears in the result body only. A conflicting pair echoes neither value.

For EXP-RES-002 and EXP-RES-004, hold work at a deterministic traversal boundary and output boundary. Use the typed IDs in `terminal_record_cases` and assert the final work count, outstanding workers and number of records. Check both tokenless concurrent cancellation cases. Repeat at the queue, and make an accepted queued call expire before dispatch. No worker may start for either stopped queued call. Hold one reused ID while dispatching another with the same ID, then verify both records and the wait for both. Issue an unrelated query during a wait and require its response before the wait completes. In the retention case keep another query running, match the newest-first order, and check that no record holds source or prompts. Only the query has a terminal record when a wait is cancelled.

Run the server from the worktree root, from a child folder and from a folder outside Git. The last two start successfully and a query reports the root problem. Exercise EOF, SIGINT, SIGTERM and a closed stdout while a query owns workers and a Git child. All work must stop, and once read-only Git ends no process it started may remain. Force a process exit during a query and check that a missing terminal record leaves the outcome unknown.
