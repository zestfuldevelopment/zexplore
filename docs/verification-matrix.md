# zexplore verification matrix

[Requirements](requirements.md) · [Architecture](architecture.md) · [Milestones](milestones.md)

**62 checks planned. 2 passed, 60 pending.** Components describe proposed implementation responsibilities. Each heading identifies the acceptance milestone.

When recording a result, link the exact implementation revision, component or symbol, test name, environment, input fixture, expected and observed outcome, date and reviewer. Use Passed, Failed, Blocked or Unsupported. Preserve earlier evidence and rerun after relevant changes. Keep sensitive payloads out of reports.

## Native targets

Run ZE-M0 corpus checks and ZE-M1 offline indexing on every host before ZE-M2 CLI and MCP acceptance. Record filesystem type, case behaviour, checkout line endings and parser versions. Compare performance within the same host configuration. Optional inference and compiler integrations need separate results.

| Host | CPU | Native execution evidence |
| --- | --- | --- |
| Linux | ARM64 | Pending |
| Linux | x86-64 | Pending |
| macOS | ARM64 | Pending |
| Windows | x86-64 | Pending |

Record results separately for each applicable requirement, release revision, OS version, CPU and configuration. Link the native run, fixture, expected and observed outcomes, date and reviewer. Cross-compilation and emulation are useful build checks. Only native runs count toward host support. A missing runner is Blocked, an untested cell is Pending and an unavailable capability is Unsupported. A successful refusal can pass its own test while the requested capability remains Unsupported. Add a row and repeat the same checks before claiming another target.

## Performance reference

The declared corpus and host for [EXP-PERF-001](requirements.md#exp-perf-001).

| Item | Declaration |
| --- | --- |
| Corpus | The nine repositories pinned in the [evaluation corpus](evaluation/corpus.md): small, medium and large ones in Rust, TypeScript and Python. The target applies to each repository. A pooled figure would hide the largest. |
| Host | The protocol's host, Linux ARM64 with 20 cores. Publish the other native hosts beside it. Record the load average, because the host is shared. |
| Queries | A fixed list of structured requests, frozen before the run. ZE-M1 covers definitions, references and literal search. ZE-M2 adds callers and callees. The list fixes the `results` limit of every query, so a small limit cannot buy speed. |
| State and timing | Index open and file cache warm. Use the warm lookup rule in [protocol section 4.8](evaluation/protocol.md#48-time): 10 warm-up queries, then at least 50 timed ones, from query sent to full response received. |
| Groups | Put each answer in the first group that fits: failed, wrong, cut short, partial, complete. |
| Wrong | It differs from a label, or a `search` answer differs, up to its `results` limit, from an independent exact search of the same files. From the second published run, also an answer with fewer results, more unresolved references or more parse failures than in the first, until the change is reviewed and a new reference is recorded. |
| Cut short | A time or byte limit, a lock, a stale index, the fallback search, or a file skipped for its size or to save time |
| Partial | The engine finished, but several symbols match, the fixed `results` limit was reached, a reference is unresolved or a file really could not be parsed |
| Timing | Complete and partial answers count with their time. The other three count as slower than every timed answer. |
| Median and 95th percentile | Use the positions in protocol section 4.8. If a position falls on an untimed answer, publish "none" and not a number. The median of an even count uses two positions, and if either is untimed the target is missed. |
| Report | For each repository: median, 95th percentile, sample count, the number of answers in each group and for each reason, and the number of unresolved references and parse failures |

## ZE-M0

| Requirement | Component | Verification method and expected result | Evidence |
| --- | --- | --- | --- |
| [EXP-COV-001](requirements.md#exp-cov-001) | Benchmark corpus | Rebuild a fixture from its manifest and reproduce its expected symbol set. Change one byte, one label and one unsupported marker in copies and require each to be rejected. | Passed 2026-12-22, for the [corpus reader only](#evidence-for-exp-cov-001) |
| [EXP-COST-001](requirements.md#exp-cost-001) | Evaluation runner | Replay a known billing fixture with several calls, a delegate, a retry, a failed run, cache reads and writes, and a missing field. Check totals, separate parent and delegate figures, and unknowns against the [protocol's worked examples](evaluation/protocol.md#45-worked-examples). Cost per success is undefined when nothing succeeds. | Pending |
| [EXP-PLAT-001](requirements.md#exp-plat-001) | Evaluation runner | Build and run the offline fixture reader on all four hosts. Compare corpus digests and labels. Record filesystem semantics and keep timing baselines separate per host. | Passed 2026-12-22, for the [embedded fixtures](#evidence-for-exp-plat-001) |
| [EXP-EVAL-001](requirements.md#exp-eval-001) | Evaluation runner | Show that the protocol commit and answer-key digest were recorded before the first run they judge. Change a label, an unsupported marker and the grading instructions in copies and require a different digest. Reject a run whose digests differ from its stage. Produce an inconclusive verdict from a synthetic set with too many missing pairs. | Pending |
| [EXP-EVAL-002](requirements.md#exp-eval-002) | Evaluation runner | Audit the published runs of both agents against the [stage plan](evaluation/protocol.md#10-staged-plan). Check pairing, shuffled order, isolation, every attempt, exclusions by arm and reason, and each unavailable arm with its cause. Screen and pilot runs do not count as the baseline. | Pending |
| [EXP-EVAL-003](requirements.md#exp-eval-003) | Decision records | Check each decision record against the [rubric](milestones.md#comparison-rubric). Every criterion needs a result or a stated unknown for every option. Rerun one measured claim per record. | Pending |

## ZE-M1

| Requirement | Component | Verification method and expected result | Evidence |
| --- | --- | --- | --- |
| [EXP-ACC-001](requirements.md#exp-acc-001) | Symbol resolver | Use duplicate names in two modules and check the chosen declaration and line. | Pending |
| [EXP-ACC-002](requirements.md#exp-acc-002) | Reference engine | Compare a real call, a comment and a shadowing local against labelled occurrences. | Pending |
| [EXP-FRESH-001](requirements.md#exp-fresh-001) | Index updater | Rename an exported function, delete a caller and compare incremental output with a clean rebuild. | Pending |
| [EXP-ACC-005](requirements.md#exp-acc-005) | Corpus scorer | Record the floors in the frozen corpus first. Score every labelled fixture by the [grading rules](design/graph-semantics.md#grading) and publish counts, precision and recall by language, edge kind and evidence class. Compare the scorer with a hand-counted example. Repeat with calls in ZE-M2. | Pending |
| [EXP-ACC-006](requirements.md#exp-acc-006) | Reference engine | Inspect every returned definition and reference for one class, a producer and a version. Mark a name-only match as syntactic in a mutated answer and require the check to fail. Repeat for callers and paths in ZE-M2. | Pending |
| [EXP-FRESH-002](requirements.md#exp-fresh-002) | Index reader | Switch revisions during a query and assert the result refers to a single generation. Change only the parser configuration and require a different configuration digest in the result. | Pending |
| [EXP-FRESH-004](requirements.md#exp-fresh-004) | Index updater | Edit, add and delete files without committing, then query at once. Compare with a clean index of the same bytes. Change more files than one update may cover and require a partial result that names them with a complete list. Stop the check at its limit and require the list to be marked incomplete. | Pending |
| [EXP-FRESH-005](requirements.md#exp-fresh-005) | Index reader | Compare digests for a clean tree, one changed byte, an untracked file, an ignored file, a changed link target and a changed submodule commit against the [digest rule](architecture.md#snapshot-identity). Under a path-limited grant, make an uncommitted edit and then a commit that touch only withheld files, and require identical results with no base revision, tree ID or object format both times. Under a full grant, require all three, and require the revision and tree ID to change after that commit. Check every [content state](architecture.md#content-state), including an ignored file and a checkout that Git converted from LF to CRLF, which must not be `exact_commit`. Commit a change of file mode only, and require a different tree ID, the same snapshot digest and no claim that the bytes differ. Change a file outside a narrowed scope and require a comparison by tree ID to be refused. In ZE-M2, compare a status request with a query, with and without a check of the current tree. | Pending |
| [EXP-EVD-001](requirements.md#exp-evd-001) | Citation builder | Reopen each citation against pinned files with Unicode and mixed line endings and compare contents. Allow no invalid citation. Change a cited file during the query and require a retry or a partial result. | Pending |
| [EXP-PERF-001](requirements.md#exp-perf-001) | Query engine | Run the pinned suite on the [performance reference](#performance-reference) after warm-up and publish sample count, median, p95 and the number in each group separately from indexing. In synthetic sets, turn timed answers into failed ones and into ones that skipped a large file, and require that the median never falls. With 50 answers, require a miss and a median of "none" at 25 timed, and a number at 26. Require a 95th percentile of "none" at 47 timed and a number at 48. Count a wrong answer that is also partial as wrong. Give a second run more parse failures than the first and require those answers to count as wrong. | Pending |
| [EXP-PERF-002](requirements.md#exp-perf-002) | Incremental indexer | Count parsed files. Expect none with no edits and exactly one after a one-file edit. Count re-resolved references separately, because a dependent file may need that without being parsed. Change the parser configuration and expect the affected files to be parsed again. Compare the answers with a clean build. | Pending |
| [EXP-PRIV-001](requirements.md#exp-priv-001) | Local engine | Use a network-disabled fixture with a harmless build marker and confirm the marker is untouched. | Pending |
| [EXP-DET-001](requirements.md#exp-det-001) | Ranker | Shuffle discovery order and compare ranked paths and tie breaks across runs. | Pending |
| [EXP-RES-001](requirements.md#exp-res-001) | Index store | Interrupt a write before publication and confirm the prior complete generation remains readable. | Pending |
| [EXP-RES-008](requirements.md#exp-res-008) | Index store | Put indexes with a newer, an older, a missing and an unrecognised version in one directory, and let a second process open one of them and finish a read. Then record every byte of the four and their companion files, run a build while the second process stays open and idle, and compare before it closes. Require no change, and a separate index with correct answers. Repeat with no write access and require the index to be reported as unusable with the version found, never an empty answer. Require `status` to list this repository's leftover files and companions, and none of another repository's. Under a path-limited grant it must give no names, count or sizes. A build that reuses, migrates or removes one of the four fails. | Pending |
| [EXP-RES-006](requirements.md#exp-res-006) | Index store | Let one process use an index and require a second one to be refused the exclusive lock, then to get it once the first has closed. Let several processes keep opening an index while another removes it under the exclusive lock and rebuilds it under the same name, at once and after a pause. Require no error and no older generation. As a control without the lock, pause a process between finding the index and opening it, remove the index and continue. On Linux this must fail. On the other hosts, record what happens. Remove an index while a process waits for the shared lock, and require that process to find it gone. Stop a build right after its first file appears and require that file to be the lock file. Leave companions without a main file, and then a `.removing` file, and require a build to use another name. From a read-only location, open an index with a lock file and require the exclusive lock to be refused outside, then open one without. Require no new files and no change to the time of last use. Move the clock and require that time to advance at most once a day elsewhere. Run on all four hosts. | Pending |
| [EXP-PLAT-002](requirements.md#exp-plat-002) | Repository walker | Index a spaced Unicode path, case variants and a link or junction outside scope. Expect distinct citations where representable, a collision diagnostic otherwise and no external content. | Pending |
| [EXP-PLAT-003](requirements.md#exp-plat-003) | Citation builder | Query paired LF and CRLF snapshots containing multibyte text. Reopen each cited range against its own digest and compare the selected logical lines. Reject a stale digest. | Pending |
| [EXP-PLAT-004](requirements.md#exp-plat-004) | Index store | Hold a reader open while replacing an index, interrupt publication and restart. Require a complete old or new generation, explicit retry on lock contention and no mixed results. | Pending |

## ZE-M2

| Requirement | Component | Verification method and expected result | Evidence |
| --- | --- | --- | --- |
| [EXP-ACC-003](requirements.md#exp-acc-003) | Graph traversal | Compare callers and callees on a diamond graph containing a cycle at depths 1, 2 and 3. Check the start symbol, two call sites in one function and an alias. Require depth 0 to be refused. | Pending |
| [EXP-ACC-004](requirements.md#exp-acc-004) | Impact analysis | Compare a SCIP fixture and a syntax-only fixture and inspect edge labels. | Pending |
| [EXP-ACC-007](requirements.md#exp-acc-007) | Graph traversal | Query a direct path, two paths of equal length, a path that needs a possible edge, no path on a complete fixture and no path beside an unresolved call. Compare order, evidence and completeness with the labels. | Pending |
| [EXP-COV-002](requirements.md#exp-cov-002) | Coverage reporter | Include an unsupported file and a broken source file and require a partial-coverage indication. | Pending |
| [EXP-COV-003](requirements.md#exp-cov-003) | Result formatter | Compare an absent symbol on a complete fixture with a query stopped at its limit, one with an unresolved call that could reach the symbol, and one that returns some results but may miss others. Name a function only in `pyproject.toml`, as an entry point, and require its callers and references to be unknown and not a verified "none", with the file named. Repeat with the name written with an escape (`ma\u0069n`), and with a `pyproject.toml` that cannot be decoded. No case may return an edge. With a README that does not name the function, require a verified answer that carries the note `not_proof_of_unused`. Require the same for Rust's `main`. Import a function and never call it, and require one reference, and a verified empty callers answer whose note does not say that nothing names the function. Add a notebook and a file of unknown format, one at a time, and require a partial answer. | Pending |
| [EXP-FRESH-006](requirements.md#exp-fresh-006) | Query engine | Query with no index, a locked index and a stale one. Require either a bounded result with a digest for each cited file and no graph claims, or a partial result with the reason, the known stale files and whether that list is complete. With no index it must be marked incomplete. Reject a result that cites both, and an empty bounded result marked verified. | Pending |
| [EXP-FRESH-007](requirements.md#exp-fresh-007) | Index reader | Ask for the check on an unchanged tree and require `match`. Then, one at a time: change a file but keep its size and modification time, add a file, delete one, change a link target, and change only an ignore rule. Require `differ` each time, with the right cause, and the index unchanged. Change a file and an ignore rule together. If the reader stops at the first difference, require `differ` with only the cause it found, and no claim that the other side matches. With the early stop turned off, require both causes. Make one file unreadable, stop the check at its limit, and change a file while it is being read. None may give `match`. Ask with no index and require `not_checked` with no digest. Replace the generation during the check and require both digests and the answer to come from one generation. Change files outside a narrowed scope, and withheld files under a path-limited grant, and require identical answers. | Pending |
| [EXP-EVD-002](requirements.md#exp-evd-002) | MCP adapter | Send the same structured request from Claude Code, Codex and the CLI. Remove only the transport fields listed in the [request contract](architecture.md#zexplore-request-and-result-contract) and compare each response with one independently written answer. | Pending |
| [EXP-API-001](requirements.md#exp-api-001) | Request parser | Send each supported operation, an unknown version, an unknown operation, an ambiguous name, a malformed request and depth 0 through both transports. Include an unknown field, a repeated key and a `null`, each also inside `limits`, and a limit from a later milestone, which is `unsupported`. Send an unknown version with a repeated key in a field that this version does not know, which is `unsupported`, and the same with a malformed or repeated correlation ID, which is `invalid`. Compare structured results and [reason codes](architecture.md#reason-codes): `unsupported` must name the part and `invalid` must cover the malformed ones. Include a `search` with empty text, one with a line break and one with depth 0, all `invalid`, and one with depth 1, which is `unsupported`. Confirm that both read no file, call no provider and report zero usage. Cause a failure after work starts and require a different code. Give a test client an unknown code and require it to report an ordinary failure. | Pending |
| [EXP-API-002](requirements.md#exp-api-002) | Request supervisor | Compare the request ID in the first event and the result. Send no correlation ID, a valid one, a malformed one and the same one twice. Require two separate requests for the repeat, and a refusal that does not repeat the malformed value. Over MCP, test with and without a progress token. Send the correlation ID in the [`_meta` key](architecture.md#request-ids-and-cancellation) alone, then in the field alone, then the same ID in both. Each time require it back in the result body only, and the request ID in both the body and the result's `_meta`. Send two different IDs in the key and the field, and require `invalid` with no work started, a request ID and neither value anywhere in the result. | Pending |
| [EXP-ISO-001](requirements.md#exp-iso-001) | Query scope | Use an excluded module and verify no hidden path, snippet or edge count leaks. Route a call path through that module and compare reachability, counts, digest and diagnostics with a repository that never contained it. Request a path outside the launch grant and require a denial. | Pending |
| [EXP-PRIV-003](requirements.md#exp-priv-003) | Diagnostics | Seed synthetic markers and inspect logs on both success and parser failure. | Pending |
| [EXP-PRIV-004](requirements.md#exp-priv-004) | Compiler data importer | Import a SCIP file beside a harmless producer marker and confirm the marker is untouched. Import data for another snapshot, for another configuration and with no recorded inputs. None may confirm an edge. | Pending |
| [EXP-RES-007](requirements.md#exp-res-007) | Index store | Leave these in one directory: an idle index of another version, an idle one with a marker and a lock file but no version, one held open by a second process, one without a lock file, an unfinished build with a lock file but no marker or version, an exported copy held open by a reader, and an unrelated file with a matching name and a lock file but no marker. Run the command without confirming and require a list with sizes and no change. Confirm, and require only the two idle indexes to be gone, with every byte of the others unchanged, a reason for each and no new lock file. Kill the command after each step of a removal. Open the index before the next run and again after it, and require the newest generation or no index, never an older one. Require the next run to finish, to remove nothing else, and to leave companion files that have no `.removing` file. Make the rename fail, and require every file to stay. Give a `.removing` file no marker, or put a new main file beside it, and require no change. Ask for a removal through a repository's settings and through MCP, and require no change. Under a path-limited grant, require a refusal with no names, count or sizes. | Pending |
| [EXP-CFG-001](requirements.md#exp-cfg-001) | Settings loader | Start with a current, a newer, a missing and a malformed version in a settings file. Require all but the first to be refused with the reason, the source and the version found, with every file unchanged. Do this for the user's file and the repository's. Then launch with repository settings turned off and an unknown version in the repository's file. Require a normal run that says repository settings were turned off and still applies the user's limits. A repository setting or a request that turns them off must have no effect. A run that falls back to defaults fails. | Pending |
| [EXP-CFG-002](requirements.md#exp-cfg-002) | Settings loader | In a repository's settings, ask for a path outside the grant, another model route and a larger budget, one at a time. None may take effect. Repeat with a launch flag that exceeds a limit in the user's settings and require a refusal. With no user setting or flag, require a repository's larger budget and new route to be refused all the same. Set a lower limit in each source in turn and require the lowest to apply. Allow different destinations in two sources and require only the shared ones, or none. Under a path-limited grant, put a lower limit in a repository settings file outside the grant and require the result to be the same as without the file. | Pending |
| [EXP-CFG-003](requirements.md#exp-cfg-003) | Settings loader | Set one value in every source and compare the reported kind of source with the expected one. For a limit shaped by two sources, require both kinds and no overruled value. With the user's file outside the grant, require "user settings" for a value it set, and no path or unused value from it. Under a path-limited grant, put a repository settings file outside the grant, once valid and once with an unknown version, and require the same result as without it. | Pending |
| [EXP-CFG-004](requirements.md#exp-cfg-004) | Settings loader | Set one ordinary setting in every source, then remove the sources one at a time and compare each result with the order in [Settings](architecture.md#settings). Do the same for one limit and require the strictest one left. Swap two sources in a copy of the documented order and require the comparison to fail. | Pending |
| [EXP-REL-001](requirements.md#exp-rel-001) | Release process | On a clean machine, rebuild each released artifact from only the commit, toolchain, locked dependencies and target it names. Compare the two without the signature and store packaging, and list those and every other difference. The files need not be identical, but a difference that is not listed fails. So does an artifact that names a commit outside the public repository, or a dependency without a locked version. | Pending |
| [EXP-DET-002](requirements.md#exp-det-002) | Graph builder | Replay a sequence of edits and compare normalized node and edge sets after each generation. | Pending |
| [EXP-RES-002](requirements.md#exp-res-002) | Request supervisor | Cancel at a fixed unit of work during traversal, and again while the result is being written. Inspect outstanding workers, terminal count, status and total work after the cancellation. In ZE-M3, repeat with a provider reply that arrives after the deadline and require one terminal result whose status does not change. | Pending |
| [EXP-RES-004](requirements.md#exp-res-004) | Request supervisor | Cancel two concurrent MCP calls that have no progress token, first without correlation IDs and then with the same one. Confirm that no reply is sent and match each call to its record by JSON-RPC ID. Compare outcome and usage with the work done. Exceed the retention limit and require the dropped count, no lost running request and an unknown outcome for the dropped call. Check that no record holds source or a prompt. | Pending |
| [EXP-PLAT-005](requirements.md#exp-plat-005) | CLI and MCP adapters | Replay the pinned corpus through CLI and stdio MCP from different absolute roots. Compare IDs, relative paths, spans, rank and completeness after excluding timings and request IDs. Include empty and cancelled queries. For a cancelled MCP query, compare its terminal record. | Pending |
| [EXP-PLAT-006](requirements.md#exp-plat-006) | Index store | Open a prepared index from a read-only directory and a read-only mount while a writer outside publishes a new one. Require a complete generation, correct answers and no new file. | Pending |

## ZE-M3

| Requirement | Component | Verification method and expected result | Evidence |
| --- | --- | --- | --- |
| [EXP-EVD-003](requirements.md#exp-evd-003) | Answer composer | Blind-review a question with missing implementation code and reject unsupported certainty. Score support for each substantive claim, and count a claim with no citation as unsupported. Include a real but irrelevant cited line and an empty answer, and require both to fail. | Pending |
| [EXP-COST-002](requirements.md#exp-cost-002) | Investigation planner | Exhaust each limit independently and check for a bounded partial response with the correct reason. Exhaust two at once and cancel at the limit, and check the reason against the [stated order](architecture.md#limits). | Pending |
| [EXP-COST-003](requirements.md#exp-cost-003) | Provider router | Remove the configured model and verify explicit failure with no substitute request. Run a deterministic query with a fake provider configured and confirm that it receives nothing. | Pending |
| [EXP-PRIV-002](requirements.md#exp-priv-002) | Provider gateway | Capture mock requests and check excluded source and unrelated parent history are absent. Point the provider at a destination that is not approved and require a refusal before any data is sent. | Pending |
| [EXP-PRIV-005](requirements.md#exp-priv-005) | Provider gateway | Use fake providers that count the bytes they receive. Send an empty list, and a list without the configured provider. Require a refusal with zero bytes sent, and require a structured request with an empty list to work. Let the permitted provider fail after its first call and require zero bytes at every other. List a destination that the launcher did not approve and require it to stay refused. Send no list, and require the result to name the destination used and to say that the request set no limit. | Pending |
| [EXP-RES-003](requirements.md#exp-res-003) | Investigation supervisor | Have a fake model request recursive delegation and confirm no additional investigation starts. | Pending |
| [EXP-COST-005](requirements.md#exp-cost-005) | Investigation planner | Use a fake provider that returns the largest allowed output, replies late and retries. Require the reserved total to stay within the limit and no call after it is reached. Fail a call without usage and require its retry to need a second reservation. Use a provider whose input size cannot be bounded and require a refusal. | Pending |
| [EXP-COST-006](requirements.md#exp-cost-006) | Provider gateway | Replay calls with full usage, one missing counter, an estimate and no request ID. Require each state to survive into the result and an unknown total wherever a part is missing. Deliver one reply after the terminal result. The first read must show it missing with its upper bound, and a later MCP read must show the measured value on the same record. | Pending |

## ZE-M4

| Requirement | Component | Verification method and expected result | Evidence |
| --- | --- | --- | --- |
| [EXP-FRESH-003](requirements.md#exp-fresh-003) | Overlay manager | Apply all three edits over a base index shared with a second worktree. Compare the edited view with a separately rebuilt snapshot and confirm the second view is unchanged. | Pending |
| [EXP-ISO-002](requirements.md#exp-iso-002) | Cache manager | Vary one thing at a time: the worktree under one permission, the permission on one worktree, and the configuration. Compare each warm answer with a cold one, and repeat after a permission is removed. | Pending |
| [EXP-ISO-003](requirements.md#exp-iso-003) | Repository router | Remove access to one dependency and confirm cached results respect that change. | Pending |

## ZE-M5

| Requirement | Component | Verification method and expected result | Evidence |
| --- | --- | --- | --- |
| [EXP-PERF-003](requirements.md#exp-perf-003) | Evaluation runner | Check the published timing report against per-phase traces, including timeouts. | Pending |
| [EXP-COST-004](requirements.md#exp-cost-004) | Evaluation runner | Compare paired baseline and assisted runs. Publish failures, total cost and quality even when savings miss the target. Apply the [verdict rules](evaluation/protocol.md#1-what-we-are-testing) and report direct lookups separately. | Pending |

## Evidence records

Each record belongs to one row above and holds for the revision it names.

Both records below use [run 51194283559](https://github.com/zestfuldevelopment/zexplore/actions/runs/51194283559), a push to main at `94dd8c2a37b8ed9556e414b72d98ee3518cd6f7a` on 2026-12-22, in which all seven jobs passed. explore-review checked its four native logs and accepts the run for both rows. explore-graph checked its logs and artifacts. All jobs used rustc 1.100.1.

| Host | Filesystem | Case-sensitive | Unicode spellings stay apart | Reader without a network, median of 5 |
| --- | --- | --- | --- | ---: |
| Linux ARM64 | ext4 | yes | yes | 11.2 ms |
| Linux x86-64 | ext4 | yes | yes | 14.4 ms |
| macOS ARM64 | APFS | no | no | 32.8 ms |
| Windows x86-64 | NTFS | no | yes | 51.7 ms |

### Evidence for EXP-COV-001

- **Component:** the corpus reader, [`zexplore-eval`](https://github.com/zestfuldevelopment/zexplore/blob/94dd8c2a37b8ed9556e414b72d98ee3518cd6f7a/crates/zexplore-eval/src/corpus.rs), and the corpus tool in `corpus/repos/verify`. This says nothing about the product's own extractor, which does not exist yet.
- **Fixture:** a small repository that the reader's tests write, with the functions `parse` and `parse_all`, and a synthetic corpus that the corpus tool's tests write. Each change is made in a copy.
- **Tests:** [`exp_cov_001_rebuilds_the_expected_symbol_set`, `exp_cov_001_one_changed_byte_is_detected`, `exp_cov_001_wrong_labels_are_detected`](https://github.com/zestfuldevelopment/zexplore/blob/94dd8c2a37b8ed9556e414b72d98ee3518cd6f7a/crates/zexplore-eval/tests/corpus.rs) and [`exp_cov_001_editing_a_label_or_unsupported_marker_fails`](https://github.com/zestfuldevelopment/zexplore/blob/94dd8c2a37b8ed9556e414b72d98ee3518cd6f7a/corpus/repos/verify/tests/corpus.rs).
- **Expected:** the reader reports exactly `src/lib.rs#parse` and `src/lib.rs#parse_all` for the rebuilt fixture, and a changed byte, label or unsupported marker is rejected.
- **Observed:** as expected on all four hosts.
- **Reviewer:** explore-review, 2026-12-22.

### Evidence for EXP-PLAT-001

- **Component:** `zexplore-eval verify`, built and run natively on each host by [checks.yml](https://github.com/zestfuldevelopment/zexplore/blob/94dd8c2a37b8ed9556e414b72d98ee3518cd6f7a/.github/workflows/checks.yml).
- **Fixture:** the five labelled fixtures in `corpus/fixtures`, each checked out with LF and with Git asked for CRLF. The nine pinned repositories were also compared.
- **Expected:** the same digests and labels on every host, with and without a network.
- **Observed:** all five fixtures pass and their digests and labels are the same on all four hosts, for both checkouts. The nine repositories have the digest `33e3334d96f0db2eb4d6dcb3c5f98e74661b9f1c7b9b11a7d44ef2c04e326146` on every host. The output without a network equals the ordinary output.
- **How the network was removed:** an empty network namespace on Linux and a sandbox profile on macOS. On Windows a firewall rule blocks the reader's program path only. That is enough for this reader, which starts no other process. It is not isolation of a process tree, so judge it again if the reader changes.
- **Times** are a baseline for each host, from a debug build and including process start. They are not a claim about speed. Of the five outputs, only the last was compared with the ordinary run.
- **Reviewer:** explore-review, 2026-12-22.

## Retired

These requirements no longer apply. Each keeps its ID and its approved text in the requirements.

| Requirement | Replaced by | What changed |
| --- | --- | --- |
| [EXP-RES-005](requirements.md#exp-res-005) | [EXP-RES-008](requirements.md#exp-res-008) | The user can remove an index of another version. The check is the same. |
