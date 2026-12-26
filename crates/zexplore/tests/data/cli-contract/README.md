# ZEXP-188 CLI contract fixtures

These are hand-written expectations for the CLI portions of EXP-API-001 and EXP-API-002. They follow the [request contract](../../../../../docs/architecture.md#zexplore-request-and-result-contract), the [verification methods](../../../../../docs/verification-matrix.md#ze-m2) and the command decision on ZEXP-188. The CLI did not generate them.

## Fixture repository

Copy `worktree/` into a fresh Git worktree and use a scratch index directory outside it. The name `load` selects the definitions at `a.py:1:5` and `b.py:1:5`. The similarly named `loads` at `a.py:4:5` is excluded. The query scoped to `a.py` has one use at `a.py:8:12`, where `run` calls the written `load`. Asking for references to `load` with both files in scope and neither specified as the defining file leaves the subject ambiguous.

The literal search for `return load()` has one match at `a.py:8:5`. The expected positions count UTF-8 bytes, start at one and use inclusive citation line ranges.

## Reading the cases

Join the rows in `requests.jsonl` to the expectations in `expected.json` by `id`. The default invocation is `zexplore query`, with the row's `stdin` written verbatim and then closed. Feed the raw request text to the binary. Parsing it first could erase a repeated key. `stdin_hex` supplies raw bytes, and `pad_stdin_to_bytes` appends ASCII spaces to the indicated total byte length. `argv`, when present, replaces the default argument list. The `client_input` row is a separate compatibility check on the reader of a result.

- A successful row exits 0 and returns the listed status, answer and completeness claims. `same_result_as` copies the answer and completeness expectations from the named case. Match symbols and sites in their listed order. `evidence_class` is the semantic value of the evidence class. The expected answer specifies the fields that establish the claim and leaves out run-specific values. For `reason_codes`, compare the full reason-code list. The ambiguous-subject fixture expects both candidates and the site at `a.py:8:12`, with `to: 0` identifying the definition in `a.py`.
- A refusal in `refusals` exits 1 and returns `status: failed` and the stated `failure.code`. Every `unsupported` case also checks `failure.part`. The result has zero `bytes_read` and `wall_ms` and contains no answer or snapshot. The harness must check that no repository files were read except settings, no index work started, and no provider was contacted. A zero usage field alone does not establish these conditions.
- A row in `cli_usage_errors` exits 2 and produces no result on stdout or start event on stderr. The missing-subcommand case emits help on stderr. A refusal by request text takes precedence over checking the root or index location.
- For `worktree-has-child-directory`, create `child` within the worktree with no Git metadata of its own. For `index-dir-is-file`, expand `$SCRATCH` to a scratch directory outside the worktree and create the indicated regular file. For `corrupt-git-index`, replace the test worktree's `.git/index` with `not a Git index\n` before invoking the binary. The root is still a Git worktree and the accepted request fails with `read_error`. The client case expects an ordinary failure when reading the sample with an unknown failure code.

Every query result is one JSON line on stdout, with result version 1 and a tool-generated request ID. Stderr is JSON Lines. `event` names `start`, `terminal` or `diagnostic`, and `version` is 1. Compare `request_id` in start, terminal and stdout without fixing its spelling. The terminal event repeats the result's `status`. Diagnostics give `code` and only numbers or fixed words beside it. Apply the correlation expectations in `correlations` to start, terminal and the result. By default there is no `correlation_id` field. `exclude_from_output` names caller-supplied values that must appear in neither stream, and the two calls listed in `distinct_request_ids` must have different tool request IDs even though their input and correlation IDs match.

The `byte-limit-stops-comparison` and `zero-byte-limit` cases read one and zero worktree bytes respectively. Both return a partial answer with `limit_reached` for `bytes_read`, an unknown empty answer and no snapshot. They emit `index_not_built` between the start and terminal events. A separate test sets a cap one byte above the size of both files together to check that the comparison and the next read during the update share the same count.

## Index command

`index-expected.json` labels independent outcomes for the same source files. The committed index first contains `a.py#load`, `a.py#loads`, `a.py#run`, and `b.py#load`. The call in `run` has one written target at `a.py:1:5`. The source contains no dynamic call that needs another target. An edit adds `new_name` to `a.py`. A stopped update leaves that definition absent from generation 1. A successful update publishes generation 2 and makes it visible.

Run the real CLI once for each outcome. On success, compare the published generation with a separate reader of the index. A stopped command gives no newly confirmed generation. Its stderr start and terminal events still carry the stdout result's ID. The cold limit cases also check the diagnostic for a first build that did not finish.

The parallel case runs two real index processes together. They both identify the same snapshot. The second can publish a new generation when check records for the same files have settled. The unchanged case uses settled files. The failed-update case gives Git an unreadable index after the first build and checks that the finished generation is still readable.
