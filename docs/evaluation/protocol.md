# Evaluation protocol

[Architecture](../architecture.md) · [Requirements](../requirements.md) · [Verification matrix](../verification-matrix.md) · [Milestones](../milestones.md)

**Version 1 · No measured run has been made.** This protocol covers [EXP-COV-001](../requirements.md#exp-cov-001), [EXP-COST-001](../requirements.md#exp-cost-001), [EXP-COST-004](../requirements.md#exp-cost-004) and [EXP-PERF-003](../requirements.md#exp-perf-003). It is frozen when it merges to `main`. Every run records the protocol commit it was made under. Section 12 says how it can change.

Claims about tools are marked **observed** (seen on the project host on 2026-12-22), **documented** (stated by the vendor, not checked here) or **unknown**.

## 1. What we are testing

> On broad exploration questions, does giving a coding agent a code-graph tool cut its frontier input tokens by at least 50%, without a material loss in correct answers?

A **comparison** is one candidate arm against the ordinary agent from the same vendor, measured in a confirmation stage (section 10, stage 3). Take the first verdict in this list whose condition holds:

| Order | Verdict | Condition |
| --- | --- | --- |
| 1 | **Inconclusive: incomplete** | More than 5% of pairs are missing, or fewer than 40 broad questions are complete. |
| 2 | **Quality loss** | The success rate is more than 5 points lower than the baseline's. |
| 3 | **Inconclusive: quality** | The quality gate fails only because its lower bound is −10 points or worse. |
| 4 | **No advantage shown** | The lower bound of the token reduction is 0 or less, or the cost gate fails. |
| 5 | **Saves tokens, target not confirmed** | The token gate fails. |
| 6 | **Supported** | All three gates pass. |

| Gate | Pass condition |
| --- | --- |
| Token | The one-sided 95% lower bound of the median paired reduction in frontier input tokens is at least 50%, and the reduction in the median (section 7) is also at least 50%. |
| Quality | The one-sided 95% lower bound of the paired difference in success rate is above −10 percentage points, and the point estimate is at least −5 points. |
| Cost | The median paired change in normalized cost is not an increase. |

**"Supported" does not mean "no quality loss".** In simulation, a candidate that is truly 5 points worse still passes the quality gate 41% of the time, and one that is 10 points worse passes 7% of the time (section 8.2). Quote the measured difference and its lower bound with every verdict.

If the candidate also leaves materially more context resident (section 4.4), the verdict carries the suffix **"with a resident-context regression"** wherever it is quoted. Direct lookups and absent symbols are reported separately and never enter the token gate. If the tool costs more on direct lookups, the recommendation is to keep those local.

A result that misses the target is published in the same form as one that meets it.

## 2. Arms

| Arm | Parent agent | Added tool |
| --- | --- | --- |
| `CC-0` | Claude Code | None. This is the ordinary baseline. |
| `CC-L` | Claude Code | Literal-search control |
| `CC-G` | Claude Code | [CodeGraph](https://github.com/colbymchenry/codegraph) over MCP |
| `CC-S` | Claude Code | [SpannerCG](https://github.com/cloudspannerecosystem/spannercg) over MCP, with Spanner Omni on the same host |
| `CX-0` | Codex | None. This is the ordinary baseline. |
| `CX-G`, `CX-S` | Codex | As above. Used only if stage 3 needs a Codex confirmation. |
| `CC-Z1`, `CC-Z2`, `CC-Z3` | Claude Code | Later: deterministic zexplore, model-assisted without the graph, and graph-assisted with a model |

Every arm keeps the agent's own search and read tools. The added tool is the only intended difference.

**Literal-search control.** `CC-L` separates the value of a *graph* from the value of *having one extra search tool and being told to use it*. It is a stdio MCP server with one tool, `search_literal(text, path_prefix?)`. It runs a fixed-string, case-sensitive ripgrep search, sorts by path and then line, and returns each match with 3 lines of context either side. Output stops at 200 matches or 32,000 bytes and says when it was cut. It has no ranking, symbols or edges. ZEXP-10 owns the runner and is asked to supply it. A graph tool that does not beat `CC-L` has not shown that its graph matters.

**Guidance.** Each external tool uses the instructions its own installer or MCP server supplies, copied verbatim into the run record. `CC-L` is told: "Use `search_literal` first when you need to find code in this repository." We report the share of runs that called the added tool at least once. Runs that ignored it stay in the analysis.

**No cross-vendor token comparison.** Claude and GPT models use different tokenizers and carry different fixed prompts. Token counts are compared only within one parent agent.

If SpannerCG cannot run on the host, or its licence does not allow publishing results, `CC-S` is recorded as Blocked with the reason. The other arms go ahead.

## 3. Isolation

### 3.1 Requirements

1. **Filesystem.** A run sees a fresh copy of the pinned repository, the agent binary, its own scratch configuration and its own arm's tool. It cannot see any zexplore checkout, another arm's tool or index, or the operator's home directory. An allowlisted mount namespace or container is required. The agents' own sandboxes are not enough: Codex's Linux sandbox could list sibling checkouts outside its working directory (observed).
2. **Index.** An index exists only in the arm that uses it. CodeGraph's authors found that their control agents reached the tool through Bash in 26 of 28 runs until it was hidden (documented).
3. **Network.** The run can reach its model provider's hosts and nothing else. An allowlisting proxy is acceptable, although the agent's shell commands can then reach those hosts too. Web search and fetch are off. The expected answers are in this public repository, so open network access would leak them.
4. **Tools.** The tool allowlist is identical across the arms of one vendor, apart from the added MCP tool. For Claude Code it is `Task`, `Bash`, `Read`, `Grep`, `Glob`, `Edit` and `Write`. The default set also contained tools that message other sessions, schedule work and trigger remote agents (observed). For Codex, turn off apps, plugins, browser, computer use, image generation, goals and hooks.
5. **Context.** No user settings, memory, hooks, skills or user MCP servers. Instruction files in the target repository (`CLAUDE.md`, `AGENTS.md`) can be read as files but are not loaded automatically.
6. **Permissions.** Nothing prompts. Question runs use a repository copy the agent cannot change. Coding runs get a writable copy.
7. **Repository copy.** No remote, and a single commit of history.

Subagents stay at each vendor's default, because delegation is part of ordinary behaviour. Section 4 counts their tokens.

### 3.2 How to meet them

The mechanism belongs to the runner (ZEXP-10). These facts constrain it:

- Claude Code's `--bare` ignores subscription logins (documented), so it cannot be used here. `--safe-mode` disables MCP servers (documented), so it cannot be used for tool arms, and every arm must use the same flags.
- `--setting-sources "" --strict-mcp-config --mcp-config <file> --disable-slash-commands`, with `CLAUDE_CODE_DISABLE_AUTO_MEMORY=1` and `CLAUDE_CODE_DISABLE_CLAUDE_MDS=1`, started with a subscription login, no MCP servers and no skills. Seven built-in plugins still loaded (observed). Add `--tools` for the allowlist.
- Codex needs `--ignore-user-config --ignore-rules`, and a fresh home directory as well: with the first flag alone it still loaded personal skills from `~/.agents/skills` (observed by explore-harness). Do not use `--ephemeral`: the per-request usage that section 4 needs is in the session record.

### 3.3 Checks on every run

The runner records the tool list, MCP servers, model, effort and versions the agent reported at startup, and compares them with the arm's manifest. It then searches the transcript for the corpus canary string, the name of any other arm's tool and any path outside the run's mounts. A mismatch or hit makes the run **contaminated**. It is rerun under the rules for invalid runs (section 6), and the count is reported per arm.

## 4. Metrics

Every metric is computed per run from recorded fields. A missing field is **unknown**. It is never replaced by zero, and any sum that includes it is also unknown.

### 4.1 One usage schema

One **request** is one model response. Each has four disjoint input counts and one output count.

| Field | Claude Code | Codex |
| --- | --- | --- |
| `uncached` | `input_tokens` | `input_tokens − cached_input_tokens − cache_write_input_tokens` |
| `cache_read` | `cache_read_input_tokens` | `cached_input_tokens` |
| `cache_write_short` | `cache_creation.ephemeral_5m_input_tokens` | `cache_write_input_tokens` |
| `cache_write_long` | `cache_creation.ephemeral_1h_input_tokens` | Not reported separately |
| `output` | `output_tokens`, including thinking | `output_tokens`, including reasoning |

`input_total = uncached + cache_read + cache_write_short + cache_write_long`

The vendors differ in a way that is easy to get wrong. Claude's `input_tokens` **excludes** cached tokens. Codex's `input_tokens` **includes** them (observed, and in the Codex 0.179.0 source). We treat Codex cache writes as part of `input_tokens` too. That is an assumption, because only zero has been observed. If a pilot run shows a nonzero value that contradicts it, amend this table before stage 2.

**Where to read it.**

- **Claude Code, main conversation:** `assistant` events in `stream-json` whose `parent_tool_use_id` is null, counted once per `message.id`. One response can emit several events that repeat the same usage. The per-event `output_tokens` is a placeholder (documented), so take output from the `usage` of the `result` events, summed.
- **Claude Code, whole run:** `modelUsage` in the last `result` event. It includes subagents. `usage` does not (documented).
- **Claude Code, delegates:** for each model, `modelUsage` minus the main conversation. This also catches any helper requests the CLI makes.
- **Codex, parent:** `token_usage_record` entries in the run's session record, counted once per `response_id`. They give the model and usage of each request, which `codex exec --json` does not (observed). Their sum must equal the `turn.completed` usage, or the run is flagged. The two matched in the smoke run.
- **Codex, delegates:** the same entries in the records of any other thread the run created. `turn.completed` leaves subagents out: in a ZEXP-10 test against a mock provider, 70,000 child tokens went unreported (observed by explore-harness). Whether child threads leave a readable record is **unknown**. Stage 0 must settle it. If they do not, all Codex arms run with `--no-subagents`, and results say so.

A run whose delegates cannot be counted has unknown FIT and unknown cost. Retries the CLI makes internally count when it reports their usage. Otherwise they are listed as unreported.

### 4.2 Frontier input tokens

**Frontier input tokens (FIT)** is the sum of `input_total` over every request in the run that a frontier model served, whether for the parent or a delegate.

A model is **frontier** if its list price for uncached input is at least half that of the arm's pinned parent model. A model with no known list price counts as frontier.

- **Repeated context counts every time it is sent.** If 20,000 tokens of context go out in 10 requests, that is 200,000 FIT. This measures what the model processes, and it matches how CodeGraph counts input.
- **Cached and uncached tokens count equally in FIT.** That keeps FIT independent of cache state, which we do not fully control. Section 4.3 applies the price difference.
- **Delegates count by model, not by role.** Claude Code's built-in Explore subagent runs on the parent's model (documented). A parent-only count would make its reading look free.
- **A cheaper explorer model does not count towards FIT.** It is reported as **delegate input** and is included in cost, so moving work to it cannot hide spending.

Report FIT with its four parts, the number of requests, and parent and delegate subtotals.

**Fixed-prompt share** = `requests × input_total of the first parent request ÷ parent input_total`. In a two-file smoke test, the first Claude Code request was already 22,281 tokens. Much of a FIT saving can come from making fewer requests, not from reading less code. This number shows how much.

### 4.3 Cost

**Observed cost** prices every request of every model, including output, at list API prices. It is an equivalent for comparison. Runs use subscriptions and are not billed this way.

**Normalized cost** is the same, except that `cache_read` in the first parent request is priced as a cache write of the type the run used. A run can start with a prompt cached by an earlier run: 19,456 of 22,281 tokens in the smoke test. Normalizing removes that head start. The cost gate uses normalized cost.

| USD per million tokens | Uncached | Cache read | Write, short | Write, long | Output |
| --- | --- | --- | --- | --- | --- |
| `claude-opus-5-6` | 4.00 | 0.20 | 5.00 | 8.00 | 20.00 |
| `gpt-6.3-astra`, requests up to 272,000 input tokens | 8.00 | 0.40 | 10.00 | 20.00 | 40.00 |

Prices are the vendors' published list prices as read on 2026-12-22. Applying the Claude row to the smoke run gives $0.034435, exactly the CLI's own figure. Add a row by amendment before using another model. Price Codex cache writes at the short rate, because the CLI does not report which kind was used.

### 4.4 Resident context

FIT is a flow. Resident context is what is still in the window at the end, which every later turn pays for. A tool can improve one and worsen the other: CodeGraph reports 62% fewer tokens processed and about 80% more retrieval context resident (documented).

Using parent requests only, in order 1 to *n*:

- **Base** = `input_total` of request 1. It includes the system prompt, tool schemas, guidance and question.
- **Final** = `input_total` of request *n*. It leaves out the final answer itself.
- **Growth** = final − base. This is the main resident-context metric.
- **Peak** = the largest `input_total`.
- **Compactions** = the number of compaction events. If there are any, growth is reported but marked as reduced by compaction.

A candidate has a **resident-context regression** if the median paired ratio of growth, candidate ÷ baseline, is at least 1.25 and its one-sided 95% lower bound is above 1. A question whose baseline growth is zero or less is left out of the ratio and counted.

### 4.5 Worked example

The smoke runs asked one question about a two-file synthetic repository. They check the arithmetic and are not results.

| | Claude Code | Codex |
| --- | --- | --- |
| Request 1: uncached / read / write | 2 / 19,456 / 2,823 | 3,012 / 8,064 / 0 |
| Request 2: uncached / read / write | 2 / 22,279 / 141 | 139 / 11,073 / 0 |
| FIT | 44,703 | 22,288 |
| Base, final, growth | 22,281, 22,422, 141 | 11,076, 11,212, 136 |

### 4.6 Quality

**Success** is 1 or 0 per run. It is 1 when the answer states every required fact in the corpus label and makes none of the claims the label marks as wrong. A run with no final answer scores 0.

- **Absent symbols:** success means saying the symbol was not found and not giving a location for it.
- **Ambiguous evidence:** success means naming the labelled candidates and saying what stays unresolved. Confidently picking one is a failure.
- **Coding tasks:** success means the hidden check passes.

**Fact coverage**, the share of required facts stated, is secondary.

**Citation validity** and **citation support** are separate scores and are never combined:

- *Validity* is mechanical. A citation is `path:start` or `path:start-end`. It is valid if the path, after removing a leading `./`, exactly matches a file in the snapshot and 1 ≤ start ≤ end ≤ the file's line count. Line count is the number of line feeds, plus one if the file does not end in one. The score is valid citations ÷ all citations, pooled over the arm. The project target is fewer than 1% invalid.
- *Support* is judged. For each valid citation, a grader sees the claim it is attached to and the cited lines with 10 lines either side, and answers *supports*, *partly* or *does not*. The score is *supports* ÷ valid citations.

An answer without citations has no citation score. The number of such answers is reported.

### 4.7 Activity

These explain a result and decide nothing: requests per run, tool calls by name, whether the added tool was called, and **follow-up reads**. Follow-up reads are `Read` calls after the first call to the added tool. Codex reads files through shell commands, so its follow-up reads are unknown.

### 4.8 Time

Report these four separately, with sample count, median and 95th percentile. Never add them together.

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

Both models default to medium effort (Claude: documented for the API; Codex: observed in its model catalogue). It is set explicitly all the same. Automatic updates are off. CodeGraph and SpannerCG versions come from ZEXP-12 and are recorded in the arm manifest before stage 1.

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
| Any parent request served by a model other than the pinned one, including automatic fallback | Invalid | Rerun |
| The added tool failed its health check before the session began | Invalid | Rerun |
| Failed an isolation check | Contaminated | Rerun |

Classification uses the recorded error category and never the answer. A run is repeated at most twice. After that, the run is missing. A question with no counted run in one arm drops out of that comparison for both arms. A pair is one block's candidate and baseline runs. Exclusions are listed by arm and reason. All attempts are published, including invalid ones.

**Tokens for incomplete runs** are set against the claim being tested:

- A candidate run that timed out, or whose FIT is unknown, counts as infinitely expensive. Its reduction is −∞, which a median can handle.
- A baseline run that timed out counts only the tokens seen, which is a lower bound. If nothing usable was recorded, it is a missing run.

A failed run or a wrong answer keeps its measured tokens. A tool that gives up early therefore looks cheap on FIT, and the quality gate has to catch it. As a second check, report **FIT per success**: total FIT over all counted runs ÷ number of successes. It is undefined if there are none, and unknown if any counted run's FIT is unknown.

## 7. Design and statistics

**Pairing.** The unit is the question. Every arm in a stage answers the same questions, on the same commits, under the same conditions.

**Order.** A block is one question at one repetition, and contains one run of each arm. Block order, and arm order within each block, are shuffled with a recorded seed. Runs in a block go one after another. At most one live session per vendor runs at a time.

**Estimates.** For question *q*, take the median FIT over its repetitions in each arm.

- **Median paired reduction** (primary): the median over questions of `1 − FIT_candidate(q) ÷ FIT_baseline(q)`.
- **Reduction in the median:** `1 − median FIT_candidate ÷ median FIT_baseline`. This is the literal wording of EXP-COST-004.

The two can disagree completely. For baselines of 100, 1,000 and 10,000 tokens and candidates of 100, 400 and 10,000, the reduction in the median is 60% while the median paired reduction is 0%: two of the three questions did not improve. The paired figure is primary because it describes a typical question and uses the pairing. The token gate still requires the second to reach 50%, so the requirement's own wording must also hold.

The other estimates are:

- **Quality difference:** the mean over questions of (candidate success rate − baseline success rate).
- **Cost and growth:** medians over questions of the paired relative change and the paired ratio.

**Intervals.** Percentile bootstrap over questions: 10,000 resamples, seed 20261222. Lower bounds are one-sided 95%. In simulation, the token bound was wrongly at or above 50% in 5–6% of trials when the true value was exactly 50%, so treat it as approximate.

**More than one candidate.** If a confirmation stage tests several candidates, use Holm's correction across them. No correction is needed for requiring several gates at once.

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

Languages are balanced as evenly as possible within each class. No repository supplies more than 6 of the 48 selected broad questions. The surplus the corpus drafts may exceed that.

The number 48 comes from the simulation in the [appendix](#appendix-power-simulation), with 3 repetitions:

| If the truth is | Chance of passing the gate |
| --- | --- |
| Token reduction of 50% | 5% |
| Token reduction of 60% | 73% |
| Token reduction of 65% | 97% |
| No quality change | 86% |
| 5-point quality loss | 41% |
| 10-point quality loss | 7% |

With 40 questions, the chance of passing when quality is unchanged falls to 80%. With 60 it rises only to 92%, for 25% more runs.

The simulation assumes a between-question spread of 0.45 in the log token ratio. CodeGraph's seven published repositories give 0.47, and no other data is available. It also assumes a run-to-run spread of 0.35 and a baseline success rate of 80%. Both are guesses that the pilot can only roughly check. With 12 questions each, the lookup and absent classes can show large effects only.

## 9. Contamination and grading

### 9.1 Training data

Popular repositories are probably in the models' training data, so an agent might answer without looking. Both arms gain equally, which shrinks real differences instead of inventing them, but it still weakens the test.

1. **Selection.** At least half of the broad questions come from recent or little-known repositories. Well-known ones are marked.
2. **Closed-book screen.** Before stage 1, each parent model answers every non-absent candidate question once, with the repository's name but no tools and no files. If either model succeeds, the question is replaced by the next one of its class in the corpus's fixed ranking whose repository is still under the 6-question cap. If the ranking runs out, the question stays and is flagged *memorized*. Citations are ignored here.
3. **Absent symbols are not screened**, because "it does not exist" can be guessed.
4. **Published answers.** Expected answers are public once the corpus merges. A model trained after that date may know them. Any later stage that uses a newer model repeats the screen and says so.

### 9.2 Freezing the answer key

Before stage 1, the corpus records one digest over the repository commits, questions, expected answers, unsupported and undecidable markers, hidden checks and grading instructions. Every run records that digest, and changing any label changes it. The key and the hidden checks are never mounted in a run. After that point a label changes only through step 6 below.

### 9.3 Blind grading

1. A script removes the arm, tool names, usage and timing from each answer, gives it a random ID and shuffles the order. It records how many replacements it made.
2. Two graders score every answer independently: `claude-opus-5-6` and `gpt-6.3-astra`, at medium effort with no tools. Each sees the question, label and answer. For support, each sees the claim and the cited lines.
3. If they disagree, a third reviewer who has not seen the arm decides from the source. This can be a person or an agent that did not write the label.
4. Before each stage, both graders score 20 planted answers, 10 right and 10 plausibly wrong. A grader below 18 of 20 is not used until its instructions are fixed.
5. A person or an independent agent checks a random 10% of the answers the graders agreed on. If more than 5% of those are wrong, the whole stage is regraded.
6. Publish raw agreement and Cohen's kappa. If the source shows a label is wrong, correct it for all arms, regrade that question everywhere and list the change.

Grader usage is reported as evaluation overhead and never charged to an arm.

## 10. Staged plan

No measured run starts until this protocol is merged. The screen and the pilot also wait for the merged runner, the recorded corpus digest and the project owner's decision on subscription use. Stages 0 and 1 are excluded from results. Each later stage needs explore-lead's go-ahead, based on the usage of the stage before it.

| Stage | Purpose | Design | Runs |
| --- | --- | --- | --- |
| 0. Smoke | Prove the runner works | Synthetic fixture | Up to 4 per vendor |
| 0b. Screen | Replace memorized questions | Up to 84 questions × 2 models, one request each | Up to 168 |
| 1. Pilot | Check isolation, timeouts, grading and usage per run | 4 pilot questions × 5 arms × 2 | 40 |
| 2. ZE-M0 baseline | Record both baselines and screen the external tools | 72 questions × (`CC-0`, `CC-L`, `CC-G`, `CC-S`, `CX-0`) × 1 | 360 |
| 3. Confirmation | Reach a verdict for one candidate | 48 broad questions × 2 arms × 3 | 288 |
| 4. Sessions | Measure resident context over three turns | 8 sessions × 3 arms × 2 | 48 sessions, 144 turns |
| 5. Coding tasks | Describe end-to-end effect | 12 tasks × 2 arms × 2 | 48 |

- **Stage 2 is exploratory for tools.** With one repetition, its quality estimate is too weak for a verdict. It can only say which candidate is worth confirming: the one with the largest median paired reduction among those whose lower bound is above 0 and whose quality point estimate is at least −5 points.
- **Stage 3 collects new runs for both arms** and does not reuse stage 2. It is optional for ZE-M0. Run it if the choice to reuse an existing tool depends on it.
- **Stage 4** compares `CC-0`, `CC-L` and the best graph tool. Each scenario asks three related questions in one session.
- **zexplore** gets its verdict in ZE-M3 or ZE-M5 by repeating stage 3 with its variants and a fresh baseline. Compare the deterministic variant with the model-assisted ones too. If they perform equally, ship the simpler one.

### Usage estimate

These are planning figures, not measurements. CodeGraph's published control runs, on an older model, processed 180,000 to 991,000 tokens each. We assume 500,000 for a broad question and 100,000 for a narrow one. At this protocol's Claude prices that is about $0.50 and $0.10. We assume 1,000,000 for a coding task. For Codex we assume the same tokens at twice the Claude cost, matching its price ratio.

| Stage | Tokens processed | List-price equivalent |
| --- | --- | --- |
| 0b. Screen | 4 million | $5 |
| 1. Pilot | 16 million | $19 |
| 2. ZE-M0 baseline, Claude arms | 106 million | $106 |
| 2. ZE-M0 baseline, `CX-0` | 26 million | $53 |
| **Needed for ZE-M0** | **152 million** | **$183** |
| 3. Confirmation, Claude | 144 million | $144 |
| 4. Sessions | 72 million | $72 |
| 5. Coding tasks | 48 million | $48 |

These figures assume no savings from any tool and leave out grading, which adds two short requests per answer plus support checks. What share of a subscription they represent is **unknown**. The pilot replaces every number here before stage 2 is approved.

**Usage stops.** Nothing is paid for beyond the existing subscriptions. Claude Code's stream reports the account's limit state (observed). Pause when any reported limit passes 80%, so other work on the account is not blocked. Stop at once if a run reports overage. Resume by starting a new block.

## 11. What gets published

Publish per-run derived metrics, arm manifests, the shuffle seed, protocol commit, all attempts with their class, grades and the analysis code. Raw transcripts stay out of the repository. Verification matrix entries stay Pending until the evidence has been reviewed.

**Limits to state with every result:**

- It covers one host, one effort level and one model per vendor.
- It covers three languages and public repositories.
- The questions were written by agents working on this project.
- Codex tool arms are not measured unless stage 3 adds them.
- The tool allowlist is narrower than a stock installation's, so the fixed prompt is smaller too.
- Both graders are the same models as the parents. They grade all arms alike, so this should not favour an arm.

## 12. Changes

Before stage 2, a reviewed pull request may change the time limits, usage estimates, field mapping, tool allowlist or price table, and may raise the sample size. The pilot may not be used to change the gates, the margin, the primary metric or the question set.

The project owner may still change the quality margin before stage 2, provided no pilot result informed the change. The pull request must say so, and must update the simulation and the figures in sections 1 and 8.

After stage 2 starts, any change makes a new version. Runs made under different versions are not combined.

| Version | Date | Change |
| --- | --- | --- |
| 1 | 2026-12-22 | First version |

## Appendix: power simulation

Needs Python 3 and NumPy. It prints the chance of passing the token gate's bound and the quality gate for each number of questions.

```python
import numpy as np

rng = np.random.default_rng(20261222)
SIMS, BOOT, REPS = 2000, 1000, 3

def lower(values, stat):
    picks = rng.integers(0, len(values), (BOOT, len(values)))
    return np.quantile(stat(values[picks], axis=1), 0.05)

def token_gate(n, reduction, between=0.45, within=0.35):
    passed = 0
    for _ in range(SIMS):
        effect = np.log(1 - reduction) + rng.normal(0, between, n)
        cand, base = (np.median(rng.normal(0, within, (n, REPS)), axis=1) for _ in range(2))
        passed += lower(1 - np.exp(effect + cand - base), np.median) >= 0.5
    return passed / SIMS

def quality_gate(n, change, baseline=0.8, spread=1.5):
    passed = 0
    for _ in range(SIMS):
        p = rng.beta(baseline * spread, (1 - baseline) * spread, n)
        q = np.clip(p + change, 0, 1)
        diff = (rng.binomial(REPS, q) - rng.binomial(REPS, p)) / REPS
        passed += lower(diff, np.mean) > -0.10 and diff.mean() >= -0.05
    return passed / SIMS

for n in (40, 48, 60):
    print(n, "token", [(r, round(token_gate(n, r), 2)) for r in (0.5, 0.6, 0.65)])
    print(n, "quality", [(c, round(quality_gate(n, c), 2)) for c in (0, -0.05, -0.10)])
```
