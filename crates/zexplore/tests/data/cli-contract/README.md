# ZEXP-188 CLI contract fixtures

These are hand-written expectations for the CLI portions of EXP-API-001 and EXP-API-002. They follow the [request contract](../../../../../docs/architecture.md#zexplore-request-and-result-contract), the [verification methods](../../../../../docs/verification-matrix.md#ze-m2) and the command decision on ZEXP-188. The CLI did not generate them.

## Fixture repository

Copy `worktree/` into a fresh Git worktree and use a scratch index directory outside it. The name `load` selects the definitions at `a.py:1:5` and `b.py:1:5`. The similarly named `loads` at `a.py:4:5` is excluded. The query scoped to `a.py` has one use at `a.py:8:12`, where `run` calls the written `load`. Asking for references to `load` with both files in scope and neither specified as the defining file leaves the subject ambiguous.

The literal search for `return load()` has one match at `a.py:8:5`. The expected positions count UTF-8 bytes, start at one and use inclusive citation line ranges.

## Reading the cases

Join the rows in `requests.jsonl` to the expectations in `expected.json` by `id`. The default invocation is `zexplore query`, with the row's `stdin` written verbatim and then closed. Feed the raw request text to the binary. Parsing it first could erase a repeated key. `stdin_hex` supplies raw bytes, and `pad_stdin_to_bytes` appends ASCII spaces to the indicated total byte length. `argv`, when present, replaces the default argument list. The `client_input` row is a separate compatibility check on the reader of a result.

- A successful row exits 0 and returns the listed status, answer and completeness claims. `same_result_as` copies the answer and completeness expectations from the named case. Match symbols and sites in their listed order. `evidence_class` is the semantic value of the evidence class. The expected answer specifies the fields that establish the claim and leaves out run-specific values. For `reason_codes`, compare the full reason-code list. The ambiguous-subject fixture asserts candidate identity and the partial reason. Candidate-site payload shape is awaiting a contract decision.
- A refusal in `refusals` exits 1 and returns `status: failed` and the stated `failure.code`. Every `unsupported` case also checks `failure.part`. The result has zero `bytes_read` and `wall_ms` and contains no answer or snapshot. The harness must check that no repository files were read except settings, no index work started, and no provider was contacted. A zero usage field alone does not establish these conditions.
- A row in `cli_usage_errors` exits 2 and produces no result on stdout. The missing-subcommand case emits help on stderr.
- `read-error-after-acceptance` records the expected outcome of a read failure after work starts. The deterministic way to cause this through the real binary is awaiting a decision. It is a pending case rather than a passing test. The client case expects an ordinary failure when reading the sample with an unknown failure code.

Every query result is one JSON line on stdout, with result version 1 and a tool-generated request ID. Stderr is JSON Lines. Compare the ID in the start event, terminal event and stdout result without fixing its spelling. Apply the correlation expectations in `correlations` to all events and the result. By default there is no `correlation_id` field. `exclude_from_output` names caller-supplied values that must appear in neither stream, and the two calls listed in `distinct_request_ids` must have different tool request IDs even though their input and correlation IDs match.

The exact event discriminator, non-result usage diagnostics, and the trigger for the post-acceptance failure are recorded as questions on ZEXP-188. The fixtures compare the supported contract without supplying answers for those choices. `bytes-before-accounting` applies while the command refuses `bytes_read` pending enforcement across the request.
