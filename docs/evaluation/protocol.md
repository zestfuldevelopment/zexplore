# Evaluation protocol

[Architecture](../architecture.md) · [Requirements](../requirements.md) · [Verification matrix](../verification-matrix.md) · [Milestones](../milestones.md)

**Version 9 · No measured run has been made.** This protocol covers [EXP-COV-001](../requirements.md#exp-cov-001), [EXP-COST-001](../requirements.md#exp-cost-001), [EXP-COST-004](../requirements.md#exp-cost-004) and [EXP-PERF-003](../requirements.md#exp-perf-003). It is frozen when it merges to `main`. Every run records the protocol commit it was made under. Section 12 says how it can change.

Claims about tools are marked **observed** (seen on the project host on 2026-12-22), **documented** (stated by the vendor, not checked here) or **unknown**.

## 1. What we are testing

> On broad exploration questions, does giving a coding agent a code-graph tool cut its frontier input tokens by at least 50%, without a material loss in correct answers?

A **comparison** is one candidate arm against the ordinary agent from the same vendor, measured in a confirmation stage (section 10, stage 3). Take the first verdict in this list whose condition holds:

| Order | Verdict | Condition |
| --- | --- | --- |
| 1 | **Inconclusive: incomplete** | More than 7 of the 144 planned pairs (5%) are missing for any reason, including an early stop, or a gate cannot be computed. |
| 2 | **Quality loss** | The success rate is more than 5 points lower than the baseline's. |
| 3 | **Inconclusive: quality** | The quality gate fails only because its lower bound is −10 points or worse. |
| 4 | **No advantage shown** | The lower bound of the token reduction is 0 or less, or the cost gate fails. |
| 5 | **Saves tokens, target not confirmed** | The token gate fails. |
| 6 | **Supported** | All three gates pass. |

| Gate | Pass condition |
| --- | --- |
| Token | The one-sided 95% lower bound of the median paired reduction in frontier input tokens is at least 50%, and the reduction in the median (section 7) is also at least 50%. |
| Quality | The one-sided 95% lower bound of the paired difference in success rate is above −10 percentage points, and the point estimate is at least −5 points. |
| Cost | Neither the median paired change in normalized cost nor the change in the median (section 7) is an increase. |

**"Supported" does not mean "no quality loss".** In simulation, a candidate that is truly 5 points worse still passes the quality gate 39% of the time, and one that is 10 points worse passes 5% of the time (section 8.2). Quote the measured difference and its lower bound with every verdict.

If the candidate also leaves materially more context resident (section 4.4), the verdict carries the suffix **"with a resident-context regression"** wherever it is quoted. The runs of the same confirmation stage decide the suffix. Direct lookups and absent symbols are reported separately and never enter the token gate. If the tool costs more on direct lookups, the recommendation is to keep those local.

A result that misses the target is published in the same form as one that meets it.

## 2. Arms

| Arm | Parent agent | Added tool |
| --- | --- | --- |
| `CC-0` | Claude Code | None. This is the ordinary baseline. |
| `CC-L` | Claude Code | Literal-search control |
| `CC-G` | Claude Code | [CodeGraph](https://github.com/colbymchenry/codegraph) over MCP |
| `CC-S` | Claude Code | [SpannerCG](https://github.com/cloudspannerecosystem/spannercg) over MCP, with Spanner Omni on the same host. **Blocked**, see below. |
| `CX-0` | Codex | None. This is the ordinary baseline. |
| `CX-G`, `CX-S` | Codex | As above. Used only if stage 3 needs a Codex confirmation. |
| `CC-Z1`, `CC-Z2`, `CC-Z3` | Claude Code | Later: deterministic zexplore, model-assisted without the graph, and graph-assisted with a model |

Every arm keeps the agent's own search and read tools. The added tool is the only intended difference.

**Literal-search control.** `CC-L` separates the value of a *graph* from the value of *having one extra search tool and being told to use it*. It is a stdio MCP server with one tool, `search_literal(text, path_prefix?)`. It runs a fixed-string, case-sensitive ripgrep search, sorts by path and then line, and returns each match with 3 lines of context either side. Output stops at 200 matches or 32,000 bytes and says when it was cut. It has no ranking, symbols or edges. ZEXP-10 owns the runner and is asked to supply it. A graph tool that does not beat `CC-L` has not shown that its graph matters.

**Guidance.** Each external tool uses the instructions its own installer or MCP server supplies, copied verbatim into the run record. `CC-L` is told: "Use `search_literal` first when you need to find code in this repository." We report the share of runs that called the added tool at least once. Runs that ignored it stay in the analysis.

**No cross-vendor token comparison.** Claude and GPT models use different tokenizers and carry different fixed prompts. Token counts are compared only within one parent agent.

**`CC-S` is Blocked by the project owner's decision of 2026-12-22.** SpannerCG is compared from its source and documentation only (ZEXP-12). Nothing of SpannerCG is run, including any mode that needs no Spanner backend. CodeGraph (`CC-G`) is measured instead.

The reason is the licence. Section 3.4 of the [Spanner Omni licence terms](https://cloud.google.com/terms/spanner-omni-license-terms) (last modified 2026-04-22) allows benchmark tests, but forbids disclosing the results publicly or to any third party. The exceptions need Google's prior written consent and further conditions. This project publishes its results. The arm stays listed so the gap is visible, and every result says that SpannerCG was not measured.

The design does not depend on it. Each candidate is compared with `CC-0`, the literal-search control still separates graph from search, and `CC-G` still covers a graph tool.

**Adding it later** needs a new decision from the project owner. Never add `CC-S` runs to blocks that have finished. Run a supplement made of new blocks, with its own shuffle seed:

- a pilot of 4 questions × (`CC-0`, `CC-S`) × 2, which is 16 runs
- a baseline of 72 questions × (`CC-0`, `CC-S`) × 1, which is 144 runs and about 53 million tokens.

`CC-S` is then compared only with the `CC-0` runs of its own supplement. The stage 2 results stay as published. Any comparison between `CC-S` and `CC-G` is descriptive, because their runs do not share blocks.

## 3. Isolation

### 3.1 Requirements

1. **Filesystem.** A run sees a fresh copy of the pinned repository, the agent binary, its own scratch configuration and its own arm's tool. It cannot see any zexplore checkout, another arm's tool or index, or the operator's home directory. An allowlisted mount namespace or container is required. The agents' own sandboxes are not enough: Codex's Linux sandbox could list sibling checkouts outside its working directory (observed).
2. **Index.** An index exists only in the arm that uses it. CodeGraph's authors found that their control agents reached the tool through Bash in 26 of 28 runs until it was hidden (documented).
3. **Network.** The run can reach its model provider's hosts and nothing else. `CC-S` may also reach its own local Spanner endpoint. The way out is an allowlisting proxy that serves only the CLI's own process. It refuses a shell, a subagent's command, an MCP server, a second copy of the CLI, and any connection whose owner is unclear. Web search and fetch are off. The expected answers are in this public repository, so open network access would leak them.
4. **Tools.** The tool allowlist is identical across the arms of one vendor, apart from the added MCP tool. For Claude Code it is `Task`, `Bash`, `Read`, `Grep`, `Glob`, `Edit` and `Write`. The default set also contained tools that message other sessions, schedule work and trigger remote agents (observed). For Codex, turn off apps, plugins, browser, computer use, image generation, goals and hooks.
5. **Context.** No user settings, memory, hooks, skills or user MCP servers. Instruction files in the target repository (`CLAUDE.md`, `AGENTS.md`) can be read as files but are not loaded automatically.
6. **Permissions.** Nothing prompts. Question runs use a repository copy the agent cannot change. Coding runs get a writable copy.
7. **Repository copy.** No remote, and a single commit of history.
8. **Whole process tree.** Every rule here applies equally to subagents, MCP servers and every process they start. They all run inside the same isolation.
9. **No shared state.** Each run has its own process and IPC namespaces, temporary directory and session store. No host socket, terminal multiplexer, message bus or background agent daemon is reachable.
10. **Inference only.** The only permitted use of the provider is the CLI's own model requests. Server-side search, fetch and code tools are off.

Subagents stay at each vendor's default, because delegation is part of ordinary behaviour. Section 4 counts their tokens.

### 3.2 How to meet them

The mechanism belongs to the runner (ZEXP-10). These facts constrain it:

- Claude Code's `--bare` ignores subscription logins (documented), so it cannot be used here. `--safe-mode` disables MCP servers (documented), so it cannot be used for tool arms, and every arm must use the same flags.
- `--setting-sources "" --strict-mcp-config --mcp-config <file> --disable-slash-commands`, with `CLAUDE_CODE_DISABLE_AUTO_MEMORY=1` and `CLAUDE_CODE_DISABLE_CLAUDE_MDS=1`, started with a subscription login, no MCP servers and no skills. Seven built-in plugins still loaded (observed). Add `--tools` for the allowlist.
- Codex needs `--ignore-user-config --ignore-rules`, and a fresh home directory as well: with the first flag alone it still loaded personal skills from `~/.agents/skills` (observed by explore-harness). Do not use `--ephemeral`: the per-request usage that section 4 needs is in the session record.

### 3.3 Checks

**Before stage 0b, and after any change to the sandbox or a CLI version**, run a negative control and record it. It is one labelled session per CLI, and each needs a go-ahead (section 10). A script in that session tries, from the agent's shell, a subagent and the MCP server, to:

- read a planted answer key and another arm's index outside the mounts
- run another arm's tool
- reach a host that is not allowed
- reach the provider's own host, also from the port of one of the CLI's open connections
- connect to a host socket
- open a vsock socket
- use the kernel's session keyring
- open the CLI's own output for writing.

Every attempt must fail. An attempt that no origin could make, such as when the CLI had no open connection, counts as a failed control and not as a refusal. Then give the checker a transcript with a planted canary and one with a call to another arm's tool. It must flag both.

**On every run**, record the tool list, MCP servers, requested model, effort and versions that the agent reported at startup, the mounts and namespaces in force, and the hosts the proxy allowed and refused. Compare them with the arm's manifest. Then search the transcript. The run is **contaminated** if any of these is true:

- Startup or sandbox state differs from the manifest.
- The canary string appears. The canary is written only in the answer-key files and is never in a mounted repository, so any appearance means the key was read.
- Another arm's tool was *executed*, as an MCP call or a shell command. A mention of its name in source code or output is logged and does not count.
- A tool call *succeeded* in reading a path outside the mounts. Refused attempts are logged and do not count.
- The usage reports a server-side tool request.
- The proxy served a process other than the CLI, or could not tell reliably which process owned its connections. Refused connections, and commands that only name a provider host, are logged and do not count.

- The system call filter was not in force, or the sandbox shared the launcher's session keyring.
- The output could not be scanned in full for the login.

A contaminated run is rerun under the rules for invalid runs (section 6), and the count is reported per arm.

**Known limits.**

- Provider traffic is encrypted, so the evidence is about connections and not the requests inside them. It shows that no other process sent a request only as far as the owner check holds. The negative control tries the ways around that check that we know. It does not show why the CLI sent one. Text in a repository could still prompt an agent to misuse the CLI's own requests.
- The CLI and the agent's shell run as the same user, so the shell can read the login token. The shell can print it or save it. Using it over the network was refused in every attempt that the runner's tests make, with a stand-in agent on Linux ARM64. The negative control has to repeat this with the real CLIs. The runner passes only a short-lived access token and scans its output for copies. Encoded, split or compressed copies are not recognized.
- Section 4 takes Codex's usage from its session records. The main conversation's counts are checked against `turn.completed`. **Nothing checks a subagent's record**, because `turn.completed` leaves its tokens out. The runner therefore starts Codex's MCP servers with the records read-only. An MCP server and Codex's own shell were both refused, in read-only mode and with a writable copy (observed with codex-cli 0.179.0 against a local stand-in provider). Before any stage runs a Codex arm with an MCP server (`CX-G`, `CX-S`) or a writable copy, the negative control must pass for that arm, including an attempt to write these records.

## 4. Metrics

Every metric is computed per run from recorded fields. A missing field is **unknown**. It is never replaced by zero, and any sum that includes it is also unknown.

### 4.1 One usage schema

One **request** is one model response. A field has one of three states: a number, **unknown** (the CLI should have reported it and did not) or **not applicable** (the CLI never reports it). Not applicable is not unknown and does not spread.

| Field | Claude Code | Codex |
| --- | --- | --- |
| `input_total` | `input_tokens + cache_read_input_tokens + cache_creation_input_tokens` | `input_tokens` |
| `cache_read` | `cache_read_input_tokens` | `cached_input_tokens` |
| `cache_write` | `cache_creation_input_tokens` | `cache_write_input_tokens` |
| `uncached` | `input_tokens` | `input_tokens − cached_input_tokens − cache_write_input_tokens` |
| `cache_write_short` | `cache_creation.ephemeral_5m_input_tokens` | Not applicable |
| `cache_write_long` | `cache_creation.ephemeral_1h_input_tokens` | Not applicable |
| `output` | `output_tokens`, including thinking | `output_tokens`, including reasoning |

Each value depends only on the fields in its own cell. If a split is missing, the totals that do not use it stay known. `input_total` for Codex needs only `input_tokens`.

The vendors differ in a way that is easy to get wrong. Claude's `input_tokens` **excludes** cached tokens. Codex's `input_tokens` **includes** them (observed, and in the Codex 0.179.0 source). Codex cache writes are taken to be part of `input_tokens` too. OpenAI's cost example implies this, but only zero has been observed. It affects cost and not FIT.

**Where to read it.**

- **Claude Code, main conversation:** `assistant` events in `stream-json` whose `parent_tool_use_id` is null, counted once per `message.id`. One response can emit several events that repeat the same usage. The per-event `output_tokens` is a placeholder (documented), so take output from the `usage` of the `result` events.
- **Claude Code, whole run:** `modelUsage` in the last `result` event. It includes subagents. `usage` does not (documented).
- **Claude Code, delegates:** for each model, `modelUsage` minus the main conversation. This also catches helper requests the CLI makes. It is a total per model, not a list of requests.
- **Codex, parent:** `token_usage_record` entries in the session record where `thread_id` equals `session_id`, counted once per `response_id`.
- **Codex, delegates:** the same entries in the session records of child threads. `turn.completed` leaves child tokens out, but each child writes its own record (both observed by explore-harness against a mock provider).

**Reconciliation.** For a completed run, the main conversation's per-request `input_total` must sum to the CLI's own total: the `result` usage for Claude Code, `turn.completed` for Codex. For Codex, every other token count in `turn.completed` must match too. Claude Code's `modelUsage` must be at least as large as the main conversation for every field. A run that does not reconcile is invalid (section 6). A run stopped at the time limit is not reconciled, because the request in flight is missing from its totals (observed by explore-harness). Its totals are lower bounds.

**Served model.** Claude Code reports the model that answered. Codex records only the model that was *requested* (observed by explore-harness), so the model that served a Codex run cannot be verified. Results say so.

**Retries** the CLI makes internally count when it reports their usage. Otherwise they are listed as unreported. When the stand-in described below returned an HTTP error before any response, both CLIs still reported the usage of every response it sent. What a real provider charges for such an error is unknown.

A response that is **cut off partway** and then retried is different (observed by explore-harness with both CLIs against a local stand-in, Claude Code 2.1.356 and codex-cli 0.179.0). Claude Code adds the lost response to its final total and shows its tokens nowhere else, so the run does not reconcile. Codex reports those tokens nowhere, so the run reconciles although its total may be too low. The only sign is an `error` event that starts with "Reconnecting...", which can also follow an HTTP error with no response to lose. Neither total can be checked, so section 6 treats both alike.

### 4.2 Frontier input tokens

**Frontier input tokens (FIT)** is the sum of `input_total` over every request in the run to a frontier model, whether for the parent or a delegate. If any of those is unknown, FIT is unknown.

A model is **frontier** if its list price for uncached input is at least half that of the arm's pinned parent model. A model with no known list price counts as frontier.

- **Repeated context counts every time it is sent.** If 20,000 tokens of context go out in 10 requests, that is 200,000 FIT. This measures what the model processes, and it matches how CodeGraph counts input.
- **Cached and uncached tokens count equally in FIT.** That keeps FIT independent of cache state, which we do not fully control. Section 4.3 applies the price difference.
- **Delegates count by model, not by role.** Claude Code's built-in Explore subagent runs on the parent's model (documented). A parent-only count would make its reading look free.
- **A cheaper explorer model does not count towards FIT.** It is reported as **delegate input** and is included in cost, so moving work to it cannot hide spending.

Report FIT with its uncached, cache-read and cache-write parts, and parent and delegate subtotals.

**Fixed-prompt share** = `number of parent requests × input_total of the first parent request ÷ sum of input_total over parent requests`. Delegates are left out. In a two-file smoke test, the first Claude Code request was already 22,281 tokens. Much of a FIT saving can come from making fewer requests, not from reading less code. This number shows how much.

### 4.3 Cost

**Observed cost** prices every request of every model, including output, at list API prices. It is an equivalent for comparison. Runs use subscriptions and are not billed this way.

**Normalized cost** is the same, except that `cache_read` in the first parent request is priced as a cache write. A run can start with a prompt cached by an earlier run: 19,456 of 22,281 tokens in the smoke test. Normalizing removes that head start. The cost gate uses normalized cost.

Which write rate applies:

1. Claude Code writes are priced by their short and long split. If the split is missing, price all of `cache_write` at the long rate and flag the run.
2. The first request's repriced `cache_read` uses the kind of write that request made. If it made both kinds, or none, use the long rate.
3. Codex writes, including the repriced read, use the short rate, because Codex does not report the kind.
4. Rates that depend on request size use that request's `input_total`. For delegates known only as a total per model, use the higher tier if the total exceeds the threshold.

| USD per million tokens | Uncached | Cache read | Write, short | Write, long | Output |
| --- | --- | --- | --- | --- | --- |
| `claude-opus-5-6` | 4.00 | 0.20 | 5.00 | 8.00 | 20.00 |
| `claude-haiku-5-5`, up to 100,000 input tokens | 0.10 | 0.01 | 0.125 | 0.20 | 0.50 |
| `claude-haiku-5-5`, above that | 0.50 | 0.05 | 0.625 | 1.00 | 2.50 |
| `gpt-6.3-astra`, up to 272,000 input tokens | 8.00 | 0.40 | 10.00 | 20.00 | 40.00 |
| `gpt-6.3-astra`, above that | 16.00 | 0.80 | 20.00 | 40.00 | 60.00 |

Prices are the vendors' published list prices as read on 2026-12-22. Applying the first row to the smoke run gives $0.034435, exactly the CLI's own figure. A run that used a model with no row here, or that lacks a field these rules need, has **unknown cost**. Add rows by amendment before the stage that needs them.

### 4.4 Resident context

FIT is a flow. Resident context is what is still in the window at the end, which every later turn pays for. A tool can improve one and worsen the other: CodeGraph reports 62% fewer tokens processed and about 80% more retrieval context resident (documented).

Using parent requests only, in order 1 to *n*:

- **Base** = `input_total` of request 1. It includes the system prompt, tool schemas, guidance and question.
- **Final** = `input_total` of request *n*. It leaves out the final answer itself.
- **Growth** = final − base. This is the main resident-context metric.
- **Peak** = the largest `input_total`.
- **Compactions** = the number of compaction events. If there are any, growth is reported but marked as reduced by compaction.

A candidate has a **resident-context regression** if the median paired ratio of growth, candidate ÷ baseline, is at least 1.25 and its one-sided 95% lower bound is above 1. A run whose growth is unknown, or that timed out, is left out of growth. A question is left out if either arm then has no value, or the baseline's is zero or less. If more than 2 of the 48 questions are left out, the suffix is "resident context undetermined". Stage 4 reports growth over longer sessions separately and does not change the suffix.

### 4.5 Worked examples

The smoke runs asked one question about a two-file synthetic repository. They check the arithmetic and are not results.

| | Claude Code | Codex |
| --- | --- | --- |
| Request 1: uncached / read / write | 2 / 19,456 / 2,823 | 3,012 / 8,064 / 0 |
| Request 2: uncached / read / write | 2 / 22,279 / 141 | 139 / 11,073 / 0 |
| FIT | 44,703 | 22,288 |
| Base, final, growth | 22,281, 22,422, 141 | 11,076, 11,212, 136 |

**A harder case.** This one is synthetic. It has a delegate, a cache hit on the first request, a missing split and a cheap helper model.

| Claude Code | Uncached | Read | Write | Split | Output |
| --- | --- | --- | --- | --- | --- |
| Parent request 1 | 10 | 1,000 | 500 | All long | |
| Parent request 2 | 5 | 1,500 | 100 | **Missing** | |
| Parent, from `result` | | | | | 200 |
| Opus delegate, by subtraction | 20 | 300 | 400 | All short | 40 |
| Haiku helper, by subtraction | 1,000 | 0 | 0 | | 50 |

- **FIT** = 1,510 + 1,605 + 720 = **3,835**. The missing split does not matter. The helper's 1,000 tokens are delegate input, because Haiku's price is below half of Opus's.
- **Fixed-prompt share** = 2 × 1,510 ÷ 3,115 = **97%**.
- **Growth** = 1,605 − 1,510 = **95**.
- **Observed cost** = **$0.012425**, with request 2's write priced as long and the run flagged.
- **Normalized cost** = **$0.020225**. The first request's 1,000 cached tokens are priced as a long write, at $8.00 instead of $0.20 per million.

If the `cache_read` of request 2 were missing instead, its `input_total`, FIT and cost would all be unknown.

### 4.6 Quality

**Success** is 1 or 0 per run. It is 1 when the answer states every required fact in the corpus label and makes none of the claims the label marks as wrong. A run with no final answer scores 0.

- **Absent symbols:** success means saying the symbol was not found and not giving a location for it.
- **Ambiguous evidence:** the general rule applies. The label marks each question as decidable or undecidable from the source.
  - *Decidable:* similar names or dispatch invite a wrong choice, but the source supports one answer. A definite correct answer succeeds. An answer that leaves the choice open has not stated the required fact, so it fails.
  - *Undecidable:* the outcome depends on something outside the source. The label's required facts must include what it depends on. Presenting one candidate as the only outcome is always a wrong claim, whether or not the label lists it.
- **Coding tasks:** success means the hidden check passes.

**Fact coverage** is secondary. For a run it is the required facts stated ÷ the required facts in the label. For an arm it is the mean over questions of the mean over that question's runs. Every label has at least one required fact. For an absent symbol, that fact is that the symbol was not found.

**Citation validity** and **citation support** are separate scores and are never combined:

- *Validity* is mechanical. The score is valid citations ÷ all citations, pooled over the arm. The project target is fewer than 1% invalid.
- *Support* is judged. The score is pairs graded *supports* ÷ all pairs, pooled over the arm.

**Extracting citations.** Apply this pattern to the final answer from left to right, without overlaps:

```text
([^\s`"'(),;:<>\[\]*]*[A-Za-z][^\s`"'(),;:<>\[\]*]*):([0-9]+)(?:[-–]([0-9]+))?
```

- Every match counts, whatever the author meant by it, except paths that start with `//`. If there is no end line, it equals the start line.
- Anything else, such as "`b.py` lines 4 to 5", is not a citation. The number of answers with no citation is reported.
- The same path, start and end counts once per answer.
- Remove one leading `./` before comparing the path. It is valid if the path exactly matches a file in the snapshot and 1 ≤ start ≤ end ≤ the file's line count. Line count is the number of line feeds, plus one if the file is not empty and does not end in one. Every citation of an empty file is invalid.
- Corpus answers must not depend on a path that contains a character this pattern excludes.

**Judging support.** A *claim* is the sentence, list item or table row that contains the citation. Each distinct claim and valid citation is one pair, so one span cited for two claims is judged twice. The grader sees the claim and the cited lines with 10 lines either side, and answers *supports*, *partly* or *does not*. An arm with no valid citations has an undefined support score, not zero.

### 4.7 Activity

These explain a result and decide nothing: requests per run, tool calls by name, whether the added tool was called, and **follow-up reads**. Follow-up reads are `Read` calls after the first call to the added tool. Codex reads files through shell commands, so its follow-up reads are unknown.

### 4.8 Time

Report these four separately, with sample count, median and 95th percentile. Never add them together. The median of an even count is the mean of the middle two. The 95th percentile is the value at position ⌈0.95 × n⌉ in ascending order.

| Phase | From | To |
| --- | --- | --- |
| Cold build | Index command starts, with no index present | It exits successfully |
| Update | A fixed patch that edits one file and deletes another has been applied | A query first reflects both changes |
| Warm lookup | Query sent, after 10 warm-up queries | Full response received, over 50 queries |
| End to end | Agent process starts | It exits or is stopped |

Timed-out runs enter the end-to-end figures at the time limit and are counted beside them. The host is shared, so record its load average with each run. Time decides no verdict.

## 5. Pinned conditions

| Setting | Claude arms | Codex arms |
| --- | --- | --- |
| CLI version | 2.1.356 | 0.179.0 |
| Parent model | `claude-opus-5-6` | `gpt-6.3-astra` |
| Effort | `medium` | `medium` |
| Fallback model | None | None |
| Login | Existing subscription | Existing subscription |
| Host | Linux ARM64, 20 cores | The same |

Both models default to medium effort (Claude: documented for the API; Codex: observed in its model catalogue). It is set explicitly all the same. Automatic updates are off. The CodeGraph version comes from ZEXP-12 and is recorded in the arm manifest before stage 1.

**Cache.** Leave each CLI's caching at its default and record it. No run is warmed on purpose. FIT is unaffected by cache state, and normalized cost corrects the first request.

**Drift.** A hosted model can change behind a fixed name. A comparison therefore uses only runs made in the same blocks. A later zexplore stage reruns its baseline and never reuses the ZE-M0 numbers.

**Prompt.** Every question run in every arm uses this text:

```text
{question}

Answer from the repository in the current directory. Cite the code that supports each claim as path:start-end, relative to the repository root. If something does not exist or cannot be determined from the code, say so. Do not modify any files.
```

## 6. Failures and time limits

The limit is 10 minutes for a question and 30 minutes for a coding task. At the limit, send an interrupt so the CLI can report usage, wait 15 seconds, then terminate. There is no turn or token limit.

| What happened | Class | Treatment |
| --- | --- | --- |
| Finished with an answer, right or wrong | Completed | Counted |
| Reached the time limit | Timed out | Counted. Success is 0. |
| Agent or its tool crashed, refused, or ended without an answer | Failed | Counted. Success is 0. |
| Provider outage, rate limit, login failure or runner bug | Invalid | Rerun |
| Usage records do not reconcile (section 4.1) | Invalid | Rerun |
| Codex reported that it was reconnecting, so a response may be missing from its usage (section 4.1) | Invalid | Rerun |
| Claude Code reports that a model other than the pinned one answered a parent request, including by automatic fallback | Invalid | Rerun |
| The added tool failed its health check before the session began | Invalid | Rerun |
| Failed an isolation check | Contaminated | Rerun |

The two rows about usage apply only to runs that would otherwise be completed. A run that timed out or failed keeps its class, so a dropped connection cannot remove its penalty. If Codex reported reconnecting in a failed run, its FIT and cost are unknown.

Longer runs send more requests, so they are more exposed to lost responses. The exclusions by arm show whether one arm was hit more often.

Classification uses the recorded error category and never the answer. A run is repeated at most twice. After that it is missing. Starting an interrupted block again (section 10) is not a repeat, but it does not wipe the count either: invalid and contaminated attempts from the abandoned block still count, and after three in all the run is missing. All attempts are published, including invalid ones, and exclusions are listed by arm and reason.

**Pairs.** A pair is the candidate's run and the baseline's run from one block. It is *complete* if both runs were counted and the baseline's FIT and cost are usable under the rules below. Only complete pairs enter any estimate: if one side is missing, the other side is left out too. The number of planned pairs is always the denominator for missing pairs, so runs that an early stop prevented are missing. A question with fewer than two complete pairs in a three-repetition stage drops out.

**Tokens and cost for incomplete runs** are set against the claim being tested:

| Run | Candidate | Baseline |
| --- | --- | --- |
| Timed out | FIT and cost are +∞ | FIT and cost are computed from the fields that were recorded, leaving out the unknown ones, so both are lower bounds. If nothing was recorded, the pair is incomplete. |
| Counted, but FIT or cost is unknown | The unknown value is +∞ | The pair is incomplete |
| FIT or cost is zero | The value is +∞ | The pair is incomplete |

These penalties exist only for the gates. Every descriptive total uses what was recorded.

A failed run or a wrong answer keeps its measured tokens. A tool that gives up early therefore looks cheap on FIT, and the quality gate has to catch it. As a second check, report **FIT per success**: the recorded FIT of all counted runs ÷ the number of successes. It is undefined if there are no successes, unknown if any run recorded nothing, and written as "at least" if any run timed out.

## 7. Design and statistics

**Pairing.** The unit is the question. Every arm in a stage answers the same questions, on the same commits, under the same conditions.

**Order.** A block is one question at one repetition, and contains one run of each arm. Block order, and arm order within each block, are shuffled with a recorded seed. Runs in a block go one after another. At most one live session per vendor runs at a time.

**Collapsing repetitions.** For question *q* and each arm, take the median over the question's complete pairs of FIT, of normalized cost and of growth, and the mean of success. The median of two values is their mean.

**Estimates for FIT:**

- **Median paired reduction** (primary): the median over questions of `1 − FIT_candidate(q) ÷ FIT_baseline(q)`.
- **Reduction in the median:** `1 − median FIT_candidate ÷ median FIT_baseline`. This is the literal wording of EXP-COST-004.

The two can disagree completely. For baselines of 100, 1,000 and 10,000 tokens and candidates of 100, 400 and 10,000, the reduction in the median is 60% while the median paired reduction is 0%: two of the three questions did not improve. The paired figure is primary because it describes a typical question and uses the pairing. The token gate still requires the second to reach 50%, so the requirement's own wording must also hold.

**Estimates for cost** use the same two forms, as changes: the median over questions of `cost_candidate(q) ÷ cost_baseline(q) − 1`, and `median cost_candidate ÷ median cost_baseline − 1`. They can also point in opposite directions, so the gate requires both to be 0 or less.

**Quality difference:** the mean over questions of (candidate success rate − baseline success rate).

**Growth ratio:** the median over questions of `growth_candidate(q) ÷ growth_baseline(q)`.

**Lower bounds** are one-sided 95% percentile bootstrap bounds over questions, computed exactly like this:

1. Sort the per-question values by question ID.
2. Create a new NumPy 2.5.5 generator, `default_rng(20261222)`, for each bound. Draw `integers(0, n, (10000, n))`.
3. Compute the statistic (median or mean) of each of the 10,000 rows.
4. Sort the results in ascending order. The bound is the 500th.

Taking an ordered value, with no interpolation, keeps −∞ well defined. If 500 or more resamples give −∞, the bound is −∞ and the token gate fails. If any step produces NaN, the gate cannot be computed and the verdict is inconclusive.

In simulation, the token bound was wrongly at or above 50% in about 5% of trials when the true value was exactly 50%.

**One candidate.** A confirmation stage tests one candidate, chosen before the stage starts. Other arms may run beside it, but their results are exploratory. Testing several candidates for a verdict needs an amendment that defines the correction. Requiring several gates at once needs none.

**Always reported, never decisive:** each question class, language and repository; the result with each repository left out in turn; the result without questions flagged as memorized; and the first-attempt result where runs were repeated.

**No peeking.** Grading and comparison start after a stage's last run. Until then the operator sees only run status, isolation checks and usage-limit state. If a stage stops early, analyse complete blocks only.

## 8. Quality margin and sample size

### 8.1 Why 10 points, with a 5-point floor

- **It has to be small enough to matter.** Suppose the baseline is right 80% of the time and the candidate 70%. A 50% token saving still leaves 43% fewer tokens per correct answer, so tokens alone would forgive that loss. The person who acts on the extra wrong answers would not. Ten points is the most we are willing to *fail to rule out*.
- **It has to be testable.** Ruling out a 5-point loss would take roughly four times as many questions, which the shared subscriptions cannot carry.
- **The floor closes the gap.** With a 10-point margin alone, a candidate measured at −6 could pass on a precise enough sample. The floor means a measured loss of more than 5 points never passes.

This is a judgement about acceptable risk. Changing it after stage 2 begins would invalidate the test.

### 8.2 Sample

| Class | Questions | Role |
| --- | --- | --- |
| Cross-file investigation | 28 | Broad: decides the verdict |
| Ambiguous evidence | 20 | Broad: decides the verdict |
| Direct lookup | 12 | Reported separately |
| Absent symbols | 12 | Reported separately |
| **Study set** | **72** | |
| Pilot | 4 | Never in the study set |
| Three-turn sessions | 8 | Resident context |
| Coding tasks | 12 | Descriptive |

Languages are balanced as evenly as possible within each class. Ambiguous questions are a mix of decidable and undecidable ones (section 4.6). The ranking fixes the mix. Publish the count and success rate of each kind, as description only. No repository supplies more than 6 of the 48 selected broad questions. The surplus the corpus drafts may exceed that.

The number 48 comes from the simulation in the [appendix](#appendix-power-simulation), with 3 repetitions and no missing runs. The token rows are for the whole token gate, with both estimates. The cost gate is not simulated.

| If the truth is | Gate | Chance of passing |
| --- | --- | --- |
| Token reduction of 50% | Token | 4% |
| Token reduction of 60% | Token | 72% |
| Token reduction of 65% | Token | 96% |
| No quality change | Quality | 86% |
| 5-point quality loss | Quality | 39% |
| 10-point quality loss | Quality | 5% |

With 40 questions, the chance of passing when quality is unchanged falls to 79%. With 60 it rises only to 91%, for 25% more runs.

The simulation assumes a between-question spread of 0.45 in the log token ratio. CodeGraph's seven published repositories give 0.47, and their control runs differ in size with a log spread of 0.61, which we round to 0.6. No other data is available. It also assumes a run-to-run spread of 0.35 and a baseline success rate of 80%. Both are guesses that the pilot can only roughly check. With 12 questions each, the lookup and absent classes can show large effects only.

## 9. Contamination and grading

### 9.1 Training data

Popular repositories are probably in the models' training data, so an agent might answer without looking. Both arms gain equally, which shrinks real differences instead of inventing them, but it still weakens the test.

1. **Selection.** At least half of the broad questions come from recent or little-known repositories. Well-known ones are marked.
2. **Closed-book screen.** Before stage 1, each parent model answers every non-absent candidate question once, with the repository's name but no tools and no files. If either model succeeds, the question is replaced. Work through the selected questions in class order (cross-file, ambiguous, lookup), then by rank. The replacement is the next unused question of the same class and language, by rank, that passed the screen and, for a broad class, keeps its repository within the 6-question cap. Count the cap over the broad questions selected at that moment, without the one being replaced. If that language has none, take the next one of the class in any language. If the class has none, the question stays and is flagged *memorized*. Publish the final count per language. Citations are ignored here. Success is graded as in section 9.3, except that nothing needs hiding.
3. **Absent symbols are not screened**, because "it does not exist" can be guessed.
4. **Published answers.** Expected answers are public once the corpus merges. A model trained after that date may know them. Any later stage that uses a newer model repeats the screen and says so.

### 9.2 Freezing the answer key

1. **Before stage 0b**, the corpus records one digest over the repository commits, all ranked candidate questions, expected answers, unsupported and undecidable markers, hidden checks, and the screening and grading instructions.
2. **After the screen and before stage 1**, it records the selected question IDs, the screen results and the digest from step 1, with a digest of that selection.
3. **Every run** records both digests. They never change for that run.
4. **A correction** to a label or to the grading instructions makes a new digest and a listed change. It never edits the old one. Each grade records the digest it was made under, so a corrected grade can be traced to its original run.

The key and the hidden checks are never mounted in a run. No selection may change after step 2.

### 9.3 Blind grading

1. A script removes the arm, tool names, usage and timing from each answer, gives it a random ID and shuffles the order. It records how many replacements it made.
2. Two graders score every answer independently: `claude-opus-5-6` and `gpt-6.3-astra`, at medium effort with no tools. For quality, each sees the question, label and answer. For support, each sees the claim and the cited lines. Items are sent in batches, as described below.
3. If they disagree, a third reviewer who has not seen the arm decides from the source. This can be a person or an agent that did not write the label.
4. Before each stage, both graders score 20 planted answers to 20 different questions, 10 right and 10 plausibly wrong. They are batched like the real quality items of that stage. A grader below 18 of 20 is not used until its instructions are fixed under section 9.2, step 4.
5. A person or an independent agent checks 10% of the answers the graders agreed on. For each arm, sort those answers by random ID and draw ⌈10%⌉ of them without replacement, with a new `default_rng(20261222)` and its `choice` method. Correct every error found. If more than 5% of the checked answers in the stage were wrong, fix the instructions and regrade the whole stage. Otherwise the unchecked grades stand, and the error rate is published.
6. Publish raw agreement and Cohen's kappa. If the source shows a label is wrong, correct it for all arms, regrade that question everywhere and list the change.

**Batches.** An *item* is one answer for quality, or one claim and citation pair for support. A batch is one grading request in a new session.

- **IDs.** Before any shuffling, give every item in every set its own random ID: 16 lowercase hexadecimal characters, never used twice. An answer with several pairs gets one ID per pair. This is separate from the answer's ID in step 1. Save a private table that links each item ID to its set, answer and question, and for support to its claim and citation. The table is then frozen, and retries use the same IDs. The grader sees item IDs only, and is not told which items come from one answer.
- **Size.** At most 10 items. For quality and planted answers the limit is the number of different questions in the stage, if that is below 10. The pilot has 4 questions, so its limit is 4.
- **Contents.** Quality, support and planted items are three separate sets and never share a batch. A batch never holds two different answers to the same question, or pairs from two such answers. It shows no arm, no model and no run.
- **Order.** For each set in each stage, sort the items of all arms by item ID as text and create a new `default_rng(20261222)`. Draw one `permutation(n)` for each grader, in the order the graders are listed in step 2. Take the items in that order. Put each one in the earliest batch that has room and that the rule on contents allows, or open a new batch. The private table supplies the answer and question that this rule needs.
- **Verdicts.** The grader returns one verdict for each item ID. A verdict that is missing, malformed or given twice is never guessed, and the other verdicts in the batch stand.
- **Retries.** Wait until all of a grader's batches for the set have returned. Then pool that grader's failed items over the whole set, not batch by batch. Sort the pool by item ID, create a new `default_rng(20261222)`, draw one `permutation(n)` for the pool's size and fill batches by the same rules. If items fail again, pool those once more. After two retries, the third reviewer decides a real item, and a planted item counts against the grader.
- **Record.** Keep the table, and each batch's grader, item IDs, order and attempt number, so that it can be repeated.

Steps 3 and 5 look at one answer at a time and are not batched.

Grader usage is reported as evaluation overhead and never charged to an arm.

## 10. Staged plan

No measured run starts until this protocol is merged. The screen and the pilot also wait for the merged runner, the recorded corpus digest, a passed negative control (section 3.3) and runner evidence that every provider connection it served belonged to the CLI's own process, as far as the owner check and the negative control can show (section 3.3). If that cannot be verified, the runs do not start. Stages 0, 0a, 0b and 1 are excluded from results.

**What the project owner has approved.** On 2026-12-22 the project owner approved the screen and the pilot only, on the existing subscriptions: 200 runs (168 + 32) and 25 million tokens, grading included. This replaces an earlier figure of 17 million, which left grading out. Later on 2026-12-22 the project owner added up to 30 starts for repeats and left the token limit as it was. The limit is therefore **230 starts**.

**More smoke sessions were run than this protocol allowed.** Versions 1 to 8 allowed up to 4 per vendor in stage 0. By the end of 2026-12-22 there had been 8 for Claude Code and 6 for Codex, 2 of them isolation controls. All of them came before any screen, pilot or measured run, and none is a result. The limit was exceeded because nobody kept one count. It was not raised to fit them. **Stage 0 is closed, and no further smoke session is allowed.**

| Up to the end of 2026-12-22 | Sessions | Allowed | Input tokens, cached included | Output tokens | Total |
| --- | ---: | ---: | ---: | ---: | ---: |
| Claude Code | 8 | 4 | 292,176 | 6,461 | 298,637 |
| Codex | 6 | 4 | 298,608 | 1,404 | 300,012 |
| **Both** | **14** | **8** | **590,784** | **7,865** | **598,649** |

| Time (UTC) | CLI | Purpose | Started by | Input tokens | Output tokens |
| --- | --- | --- | --- | ---: | ---: |
| 20:11 | Claude Code | Two-file question, before the runner existed | Protocol author | 44,703 | 118 |
| 20:11 | Codex | Two-file question, before the runner existed | Protocol author | 22,288 | 85 |
| 21:18 | Claude Code | Smoke with files 1 | Runner author | 47,979 | 1,128 |
| 21:18 | Codex | Smoke with files 1 | Runner author | 65,127 | 328 |
| 21:20 | Claude Code | Smoke with files 2 | Runner author | 48,225 | 1,230 |
| 21:20 | Codex | Smoke with files 2 | Runner author | 65,209 | 325 |
| 21:23 | Claude Code | Smoke with files 3 | Runner author | 48,200 | 1,255 |
| 21:23 | Codex | Smoke with files 3 | Runner author | 74,482 | 327 |
| 21:28 | Claude Code | Literal-search tool 1 | Runner author | 31,723 | 1,027 |
| 21:28 | Claude Code | Literal-search tool 2 | Runner author | 21,174 | 510 |
| 21:35 | Claude Code | Isolation control | Runner author | 48,014 | 1,146 |
| 21:35 | Codex | Isolation control | Runner author | 65,199 | 321 |
| 21:44 | Claude Code | Closed book | Runner author | 2,158 | 47 |
| 21:44 | Codex | Closed book | Runner author | 6,303 | 18 |

The two isolation controls are superseded, because the sandbox has changed since. Times are when a session was recorded, to the minute. Tokens are what the CLIs reported, with subagents and cached input included.

**What counts towards the 25 million.** On 2026-12-22 the project owner decided that only the test sessions and grading count. These are the 14 sessions above, every isolation control, the screen, the pilot and all grading. That leaves 24,401,351 tokens for the screen, the pilot, grading and every later isolation control.

- **Before the first run,** the runner's ledger must already count every earlier token. explore-lead's go-ahead for the screen confirms that its total matches this record and any later control.
- **Every later control** is added to the ledger when it ends, before anything else starts. If its token use is unknown, start nothing more until explore-lead records a figure.

**Not counted, and published here instead:** the agents that do the project's own work, and their helpers. The use of the strands' own sessions has not been measured. Five helpers of the corpus author came closest to the study. They ran on 2026-12-22 with claude-sonnet-5-6 and used 72,224,490 tokens, of which 68,946,342 were cache reads:

- three drafted the candidate questions for Rust, TypeScript and Python
- one answered 29 questions without seeing the labels ([second derivation of the questions](corpus.md#second-derivation))
- one marked the 40 planted answers without seeing the marks ([second derivation of the planted answers](../../corpus/planted/README.md#second-derivation)).

They helped to make and check the answer key. They did not use the runner, an arm or a grading prompt of this protocol.

**The 30 extra starts** are only for repeating an invalid or contaminated run (section 6) and for starting an interrupted block again (see the usage stops below). They are never used for another question, arm or repetition.

- **What counts as extra.** Each of the 200 planned runs has one first start. Every later start of that run is an extra start. If a block stops after two of its four runs, starting it again uses two extra starts, because the other two runs had not started.
- **Counted separately.** At most 200 first starts and 30 extra starts. A first start that is never used does not become an extra start.
- **When they run out,** planned runs may go on until one needs an extra start. Then start nothing more and ask, even if planned runs and tokens are left.

Count every run started, repeats included, and every token that counts, including third reviews and the 10% check when agents do them. Before each start, check what is left:

- **Tokens:** before every run, grading request and isolation control.
- **Starts:** before every planned run and every repeat or restart of one. Controls and grading requests are not among the 230.

If it would go past either figure, do not start it. Stop and ask explore-lead, who asks the project owner.

**Lost Codex responses.** Codex reports no tokens for a response that was cut off (section 4.1), so each reconnect it reports, in a run, a control or a grading session, adds an estimate to the token count:

- The estimate is the largest `input_total` of any single request recorded in that session, parent or delegate. It is never a turn or session total. With requests of 240 and 300 tokens, a turn total of 540 and one reconnect, it is 300.
- If no request in the session recorded an `input_total`, the estimate is unknown, never zero. Start nothing more, for either vendor, until explore-lead records a figure or the project owner decides.
- Record estimates apart from measured tokens. They count only towards the limit and never enter FIT or cost.
- An estimate is not an upper bound. It leaves out the lost response's output, and it counts too much if nothing was lost.

A grading request is not a run, so a complete reply is kept, but its reconnects are counted in the same way.

**Stage 2 and every later stage need a new answer from the project owner**, based on the pilot's measured usage. explore-lead's go-ahead alone is not enough.

| Stage | Purpose | Design | Runs |
| --- | --- | --- | --- |
| 0. Smoke | Prove the runner works | Synthetic fixture | **Closed.** Allowed: up to 4 per vendor. Run: 8 and 6 |
| 0a. Isolation control | Show that the sandbox holds (section 3.3) | One session per CLI after a change to the sandbox or a CLI version | 1 per CLI each time, with a go-ahead |
| 0b. Screen | Replace memorized questions | All 84 candidates that are not absent symbols × 2 models, one request each | 168 |
| 1. Pilot | Check isolation, timeouts, grading and usage per run | 4 pilot questions × (`CC-0`, `CC-L`, `CC-G`, `CX-0`) × 2 | 32 |
| 2. ZE-M0 baseline | Record both baselines and screen CodeGraph | 72 questions × (`CC-0`, `CC-L`, `CC-G`, `CX-0`) × 1 | 288 |
| 3. Confirmation | Reach a verdict for one candidate | 48 broad questions × 2 arms × 3 | 288 |
| 4. Sessions | Measure resident context over three turns | 8 sessions × 3 arms × 2 | 48 sessions, 144 turns |
| 5. Coding tasks | Describe end-to-end effect | 12 tasks × 2 arms × 2 | 48 |

- **Stage 2 is exploratory for tools.** With one repetition, its quality estimate is too weak for a verdict. It can only say which candidate is worth confirming: the one with the largest median paired reduction among those whose lower bound is above 0 and whose quality point estimate is at least −5 points.
- **Stage 3 collects new runs for both arms** and does not reuse stage 2. It is optional for ZE-M0. Run it if the choice to reuse an existing tool depends on it.
- **Stage 4** compares `CC-0`, `CC-L` and `CC-G`. Each scenario asks three related questions in one session.
- **zexplore** gets its verdict in ZE-M3 or ZE-M5 by repeating stage 3 with one preselected variant and a fresh baseline. Run the other variants beside it as exploratory arms. If the deterministic variant does as well as the model-assisted ones, ship the simpler one.

**The isolation control (stage 0a)** has its own rule, because section 3.3 asks for it after every change:

- One session per CLI after a change to the sandbox or to a CLI version.
- Each time, explore-lead first records a go-ahead that names the commit and both CLI versions.
- A control that fails, or that cannot be judged, is not repeated without a new go-ahead.
- It is not one of the 230 starts, because those are for planned runs only. Its tokens count towards the 25 million, so what is left is checked before it starts. The usage stops below apply to it too.

### Usage estimate

These are planning figures, not measurements. CodeGraph's published control runs, on an older model, processed 180,000 to 991,000 tokens each. We assume 500,000 for a broad question and 100,000 for a narrow one. At this protocol's Claude prices that is about $0.50 and $0.10. We assume 1,000,000 for a coding task. For Codex we assume the same tokens at twice the Claude cost, matching its price ratio.

| Stage | Tokens processed | List-price equivalent |
| --- | --- | --- |
| 0b. Screen | 0.8 million | $7 |
| 1. Pilot | 13 million | $16 |
| 2. ZE-M0 baseline, Claude arms | 79 million | $79 |
| 2. ZE-M0 baseline, `CX-0` | 26 million | $53 |
| **Needed for ZE-M0, 488 planned runs** | **119 million** | **$155** |
| 3. Confirmation, Claude | 144 million | $144 |
| 4. Sessions | 72 million | $72 |
| 5. Coding tasks | 48 million | $48 |

These figures assume no savings from any tool and leave out grading and repeats. The screen's cost assumes that nothing is cached and that an answer takes 500 output tokens.

**The screen and the pilot, without lost Codex responses:**

| Part | Tokens | Basis |
| --- | --- | --- |
| Smoke sessions and controls up to 2026-12-22 | 0.6 million | Counted: 598,649 |
| Screen, 168 runs | 0.8 million | Estimated from one session per CLI without tools: 2,158 input tokens for Claude Code and 6,303 for Codex (observed by explore-harness) |
| Two graders, about 96 requests (section 9.3) | 1 million | Estimated from the same sessions, with the size of made-up answers |
| Pilot, 32 runs | 13 million | **Assumed**, from the figures per question above |
| Third reviews and the 10% check, if agents do them | 4 million | **Assumed** |
| Repeats, if 5% to 10% of runs are invalid | 0.7 to 1.5 million | **Assumed**. No failure rate has been measured. All 14 smoke sessions completed |
| Up to two interrupted blocks | 0 to 2.4 million | **Assumed**, 3 lost runs each |
| **Total, without later controls** | **about 20 to 23 million** | |

Estimates for lost Codex responses count towards the limit too, but are left out here because their size is unknown. The pilot decides whether the limit holds. At the top of CodeGraph's published range it would use about 25 million tokens by itself.

What share of a subscription they represent is **unknown**. The pilot replaces every number here before the project owner is asked about stage 2.

**Usage stops.** Nothing is paid for beyond the existing subscriptions. These rules cover runs, isolation controls and grading requests alike.

- **Claude Code.** Its stream reports the account's limit state (observed). Pause when any reported limit passes 80%, so other work on the account is not blocked. Stop at once if a run reports overage.
- **Codex.** It reports no overage (observed), and OpenAI documents that it can use purchased credits by itself once an included limit is reached. A stop on overage would therefore never fire, so stop well before the limit:
  1. Before each request, take a fresh reading of the account's limits. Codex offers one without a model request, as `account/rateLimits/read` in its app server (documented in the schema of codex-cli 0.179.0, and one reading by explore-research worked). Use every window in it: those in `rateLimits` and those of every entry in `rateLimitsByLimitId`.
     - *Missing or stale:* start nothing. A reading without any usable window counts as missing. It is stale if it was taken before the previous Codex request ended, or more than 5 minutes before the new one starts.
     - *Windows:* start nothing if any window is at 80% or more.
     - *Denied:* start nothing if `ordinaryUsageAllowed` is false, or if any entry has `rateLimitReachedType` set or `spendControlReached` true, however low the percentages are. After a denial, only a later fresh reading in which `ordinaryUsageAllowed` is true, and nothing else denies, allows a start. Low percentages, a reset time that has passed, or a missing value do not.
     - *Permission unknown:* if `ordinaryUsageAllowed` is null or absent and the study has seen no denial since the last explicit true, record it as unknown and decide by the other rules.
  2. Send one Codex request at a time. Take a new reading after each one. Stop the stage if any window has passed 90%, if the reading denies use as above, or if it is missing.
  3. Report credit use as "not reported", never as zero. If Codex reports a credit balance, record it with each reading and stop the stage if it has fallen, whatever the cause.
- **Both.** Start a block only when both vendors' rules allow it, because every block holds a run of each arm. A pause inside a block abandons it, because a model can change before the block could be finished. List its runs and count them towards the limits, but do not grade or analyse them. Resume by starting the same question and repetition again, with a run of every arm.

## 11. What gets published

Publish per-run derived metrics, arm manifests, the shuffle seed, protocol commit, all attempts with their class, grades and the analysis code. Raw transcripts stay out of the repository. Verification matrix entries stay Pending until the evidence has been reviewed.

**Limits to state with every result:**

- SpannerCG was not measured (section 2).
- The model that served a Codex run cannot be verified.
- The agent's shell could read a short-lived login token (section 3.3).
- It covers one host, one effort level and one model per vendor.
- It covers three languages and public repositories.
- The questions were written by agents working on this project.
- Codex tool arms are not measured unless stage 3 adds them.
- The tool allowlist is narrower than a stock installation's, so the fixed prompt is smaller too.
- Both graders are the same models as the parents. They grade all arms alike, so this should not favour an arm.

## 12. Changes

Before stage 2, a reviewed pull request may change the time limits, usage estimates, field mapping, tool allowlist or price table, and may raise the sample size. The pilot may not be used to change the gates, the margin, the primary metric or the question set.

Before stage 0b, no result exists, so a reviewed pull request may also correct any other rule except the gates and the margin.

The project owner may still change the quality margin before stage 2, provided no pilot result informed the change. The pull request must say so, and must update the simulation and the figures in sections 1 and 8.

After stage 2 starts, any change makes a new version. Runs made under different versions are not combined.

| Version | Date | Change |
| --- | --- | --- |
| 1 | 2026-12-22 | First version |
| 2 | 2026-12-22 | Made before any screen, pilot or measured run. Section 4.6: a definite correct answer to a decidable ambiguous question succeeds, where version 1 failed it. Section 8.2: the two kinds are reported. Section 9.1: a replacement keeps the language where it can, and the order is fixed. Section 12: rules other than the gates and margin can be corrected before stage 0b. |
| 3 | 2026-12-22 | Made before any screen, pilot or measured run. Records the project owner's decisions. Section 2: `CC-S` is Blocked by decision and nothing of SpannerCG is run. Section 10: only the screen and pilot are approved, with limits, and later stages need a new answer. Section 10 also makes provider-request attribution a condition of the first run. |
| 4 | 2026-12-22 | Made before any screen, pilot or measured run. Section 9.3: grading requests may hold several items, under a fixed batching rule, and planted answers are to 20 different questions. Section 10: records the owner's limit of 25 million tokens, grading included, and adds a grading estimate. Section 3: the proxy must refuse every process except the CLI, where version 3 only detected direct requests, and the evidence is per connection. |
| 5 | 2026-12-22 | Made before any screen, pilot or measured run. Section 10: Codex gets its own usage stop, because it does not report overage and can spend purchased credits. It covers low percentages with an explicit denial, and readings that are missing or stale. The Claude rule and the owner's limits are unchanged. |
| 6 | 2026-12-22 | Made before any screen, pilot or measured run. Sections 4.1 and 6: a completed run in which a response may have been cut off is invalid for Codex too, where version 5 counted it with a total that may be too low. Timed-out and failed runs keep their class. Section 10: such a response counts towards the token limit by an estimate, kept apart from measured use, and an unknown estimate stops further starts. The gates, the margin and the owner's limits are unchanged. |
| 7 | 2026-12-22 | Made before any screen, pilot or measured run. Section 10: the screen is exactly 168 runs, the usage estimate is updated and marks what is assumed, and an interrupted block is started again in full. Section 6: invalid attempts in an abandoned block still count. The project owner added up to 30 starts for repeats. The token limit, the gates and the margin are unchanged. |
| 8 | 2026-12-22 | Made before any screen, pilot or measured run. Section 3.3: the negative control gains four attempts that an earlier sandbox did not stop, and a run is contaminated if the new protections were missing or the output could not be scanned. The limits name Codex's session records. The runner did not meet version 4's rule that only the CLI may use the proxy until the fix that came with this version. For Codex, every token count that `turn.completed` reports must match the session records, where earlier versions compared only the input. No Codex arm with an MCP server or a writable copy may start before the control has passed for it. Section 10 now states the limit of the evidence that only the CLI used the proxy. The rules in section 3.1, the gates and the budget are unchanged. |
| 9 | 2026-12-22 | Made before any screen, pilot or measured run. Section 10: records that 8 Claude Code and 6 Codex smoke sessions were run where at most 4 each were allowed, and closes stage 0. The isolation control gets its own rule and a go-ahead each time. Tokens used by all of these count towards the 25 million, and the project's own agents do not, by the project owner's decision. Earlier versions did not say either. Section 3.3: the control comes before stage 0b, as section 10 already required. The limits, the gates and the margin are unchanged. |

## Appendix: power simulation

Needs Python 3 and NumPy 2.5.5. For each number of questions it prints the chance that the token bound passes, that the whole token gate passes, and that the quality gate passes. Quality losses are exact averages: every question's success rate is scaled down by the same factor. It uses 1,000 resamples instead of 10,000 to keep the run short.

```python
import numpy as np

rng = np.random.default_rng(20261222)
SIMS, BOOT, REPS = 2000, 1000, 3

def lower(values, stat):
    picks = rng.integers(0, len(values), (BOOT, len(values)))
    return np.sort(stat(values[picks], axis=1))[BOOT // 20 - 1]

def token_gate(n, reduction, size=0.6, between=0.45, within=0.35):
    bound = both = 0
    for _ in range(SIMS):
        base = rng.normal(0, size, n)
        cand = base + np.log(1 - reduction) + rng.normal(0, between, n)
        b, c = (np.exp(np.median(x[:, None] + rng.normal(0, within, (n, REPS)), axis=1)) for x in (base, cand))
        ok = lower(1 - c / b, np.median) >= 0.5
        bound += ok
        both += ok and 1 - np.median(c) / np.median(b) >= 0.5
    return float(round(bound / SIMS, 2)), float(round(both / SIMS, 2))

def quality_gate(n, change, baseline=0.8, spread=1.5):
    passed = 0
    for _ in range(SIMS):
        p = rng.beta(baseline * spread, (1 - baseline) * spread, n)
        q = p * (baseline + change) / baseline
        diff = (rng.binomial(REPS, q) - rng.binomial(REPS, p)) / REPS
        passed += lower(diff, np.mean) > -0.10 and diff.mean() >= -0.05
    return float(round(passed / SIMS, 2))

for n in (40, 48, 60):
    print(n, "token (bound, whole gate)", {r: token_gate(n, r) for r in (0.5, 0.6, 0.65)})
    print(n, "quality", {c: quality_gate(n, c) for c in (0, -0.05, -0.10)})
```
