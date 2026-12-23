# zexplore-eval

Checks the evaluation fixtures offline, runs isolated agent sessions and schedules the screen and pilot of the [evaluation protocol](../../docs/evaluation/protocol.md).

```sh
# Check bytes, digests, labels and expected answers. No network, no login. Any host.
cargo run -p zexplore-eval -- verify corpus/fixtures/*/manifest.json

# Normalise a recorded event stream. Codex also needs its session records.
cargo run -p zexplore-eval -- usage claude stream.jsonl
cargo run -p zexplore-eval -- usage codex stream.jsonl session-*.jsonl

# Run one session. Linux with bubblewrap only. With a login it also needs
# --go-ahead <json>, the recorded go-ahead described below.
cargo run -p zexplore-eval -- session config.json --out /somewhere/outside/any/repository

# Try to break the isolation from a shell, a subagent and an MCP server. This
# uses a login, so it always needs the go-ahead.
cargo run -p zexplore-eval -- control claude --binary <native binary> --model <name> --run-id <id> --out <dir> --go-ahead <json>
```

Exit status: 0 passed, 1 failed, 2 could not run, 3 blocked by this host.

## Check it alone

[`standalone.toml`](../../standalone.toml) says how to build and check this repository from a fresh clone with no account. Only the first two commands need a network.

```sh
cargo fetch --locked
cargo fetch --locked --manifest-path corpus/repos/verify/Cargo.toml
export CARGO_NET_OFFLINE=true
cargo build --workspace --locked
cargo test --workspace --locked --no-default-features
cargo test --locked --manifest-path corpus/repos/verify/Cargo.toml
cargo install --locked --path crates/zexplore-eval --root /some/empty/directory
cd corpus/fixtures && /some/empty/directory/bin/zexplore-eval verify */manifest.json
```

The last command prints `"status": "pass"` for each of the five fixtures and exits 0. This is a demonstration of the fixture check. It says nothing about zexplore's own index, which does not exist yet.

`--no-default-features` leaves out the session tests, which need bubblewrap. On Linux, run `cargo test --workspace` to include them.

## Sessions

`session` reads a JSON file. Its fields are documented on `Config` in [`src/session.rs`](src/session.rs). A measured run must name the protocol commit, the canary and both frozen corpus digests.

Leave out `manifest` for a session without tools or files, as the closed-book screen and the graders need. Set `grading` for a grading request: its complete reply is kept even if Codex reconnected, where a run would be invalid. The workspace is then empty, `corpus` in the record is an empty string, and any setting that would add a tool or a file is refused. The run is contaminated if the agent calls a tool, even one that is refused, if the CLI offered a tool it should not have, or if the list of tools is missing or cannot be read. `findings.tool_attempts` shows whether there were any calls. It can undercount when different calls were recorded in different places. Codex 0.179 cannot switch off four tools. `exec` and `wait` are refused when called. `request_user_input_async` and `send_message_to_user_async` only write to Codex's own output.

**A session with a login needs a go-ahead.** `session` and `control` refuse to start one without `--go-ahead <json>`. `study` does not read this file, but it needs explore-lead's recorded go-ahead all the same ([protocol section 10](../../docs/evaluation/protocol.md#10-staged-plan)). A ledger with room left is no permission. The file says who allowed what:

```json
{
  "given": "the board message with the go-ahead",
  "commit": "the full commit that the runner was built from",
  "claude": { "version": "2.1.356", "sessions": 1 },
  "codex": { "version": "0.179.0", "sessions": 1 }
}
```

- It is refused for another commit, for a runner built with uncommitted changes in its own folder or in the workspace's `Cargo.toml` or `Cargo.lock`, for another CLI version, and for a CLI it does not name.
- Each start is written to `<json>.starts` before the CLI runs, so a session that fails still counts. When the starts are used up, a new go-ahead is needed.
- It guards against oversight, not against intent: a person can still write or copy the file.

Each run writes `<out>/<run_id>/`:

| File | Contents |
| --- | --- |
| `record.json` | Derived metrics. No prompt, transcript, login or host path, so it can be published. |
| `stdout.jsonl`, `stderr.txt`, `sessions/`, `answer.txt` | Raw output. **Never commit it.** The runner refuses an output directory inside a repository. |
| `workspace/` | The agent's copy of the source |
| `quarantine/` | All of the raw output, if a credential was found in it or it could not be scanned in full |

`class` is the protocol's class for the run (section 6) and `problems` says why. In `usage`, null means unknown. Fields named in `not_applicable` are ones the CLI never reports. `notes` says when a total may be wrong, for example after a response was cut off and retried. Claude Code counts the lost attempt in its total without showing it, so such a run does not reconcile. Codex does not count it anywhere.

## Usage report

Linux only. When a stage is over, `report` turns the study directory into metrics that are safe to commit, and those into the report on what the runs used.

```sh
zexplore-eval report collect <dir> metrics.json screen=<grades.json> pilot=<grades.json>
zexplore-eval report render metrics.json > report.md
```

- **Refused:** a record whose protocol commit, digests, program, model, effort, tools or label differ from its stage's plan, or whose repository is not in it. `render` makes these checks again on the metrics file. It does not notice other changes to it, such as an edited token count. Also refused are grades that were made for another stage, leave out a completed run, or name a run twice.
- **Not before the end:** a stage with runs still to make is refused, as the protocol allows no early look. `--stopped-early` is for a stage that will not go on, and uses only blocks in which every run was made.
- **Extra starts:** every start of a planned run after its first, with the reason for each (protocol section 10). The reason is the invalid or contaminated attempt before it, or what stopped its block. Some stops leave no line in the ledger, such as a person stopping the runner, and are "not recorded". Attempts in a block that was started again are listed and in the totals, but not analysed.
- **Limit readings (EXP-COST-001):** the reading that each start relied on, grading included. Codex is read directly before each request, and the ledger holds that order but no time. The code sets no limit on the time between the two, in which it only saves the reading. Claude Code reports its limits only while it runs, so its age is counted from the start of the session that reported them, as the most it can be. A reading counts as from before a pause after anything in the ledger that shows that the runner stopped, or more than 5 minutes without a session, which includes a long index build. That is a stop, a resume, a refused Codex reading, a session of unknown use, a figure that a person entered, a block begun again, and the change from one stage to the next or to its grading. A person who stops the runner between two blocks, or while it grades, leaves no line, so that pause is not shown if it was shorter. Starts without a current reading are listed apart. A reading that a person took by hand is not in the ledger, so it is not shown.
- **Not kept:** prompts, answers, arguments, session identifiers and local paths. Limits other than an account's named windows are left out.
- **Figures** follow sections 4.2, 4.3 and 6 of the protocol, and [`src/cost.rs`](src/cost.rs) is tested against its worked examples. A figure that lacks a field is unknown, and so is a sum or a rate that needs it. The known part is then shown apart. One from a stopped run is "at least". No rate is given over such a bound.
- **Charges** count as grading only if they were entered with `grading`, which is refused before the first session. Those entered before it, or with `other` or `estimate`, and every `charge-control` raise the use and leave the estimate for grading alone. A later charge that does not say what it was makes grading unknown. `estimate` is for responses that Codex lost in a control. It is also shown with the runner's own estimates, and that row is "at least" while any charge does not say what it was. A charge's `<id>` and reason are not kept.
- **The estimate for stage 2** goes from the cheapest pilot question of each kind to the dearest. With so few questions it is a range and not a confidence interval.

## Blind grading

`grade` scores recorded answers as sections 4.6 and 9.3 of the protocol require. It never starts a session. `study grade` sends its batches, through the scheduler's `Sender`, which also counts the tokens.

1. `grade prepare` freezes the answers into `<dir>/private/table.json`. It hides what shows the arm, gives every item a random ID, and pairs each claim with its cited lines.
2. `study grade` sends the batches. Each reply is saved as it arrives, so a stopped stage goes on where it left off. Both graders score the 20 planted answers first, and one below 18 stops the stage before any real answer is sent.
3. `grade status` writes one page for each item that needs a reviewer: `sheets/third/` where the graders disagreed or gave no usable verdict, `sheets/check/` for the 10% sample.
4. `grade decide` records a reviewer's reply, exactly as the page asks for it: `{"reviewer": "...", "verdicts": [...]}`. Give it one reply at a time, or join the `verdicts` of one reviewer.
5. `grade report` writes `grades.json`, which holds numbers and IDs only. It refuses while any item lacks its reviewer.

`--answers` is a JSON array with one entry for each counted run: `run_id`, `question_id`, `arm`, `model`, `class`, `answer` and `record`, the path to its `record.json`. A relative path starts at the answers file. Only a `completed` run is graded. A `failed` or `timed_out` run scores 0 whatever text it left, and its citations are not counted.

**A run from another stage is refused (EXP-EVAL-001).** `--label` is the label its runs carry: `pilot` for the screen and the pilot, `measured` for later stages, `smoke` only for a rehearsal with test doubles. `--protocol` is the commit of the frozen protocol, `--key` the answer-key digest that `zexplore-corpus freeze` prints, and `--selection` the digest of the question selection, which every stage except the screen needs. Each run's `record.json` must hold the same four values. It must also agree with the entry on run ID, model, class and the answer's digest. `grades.json` repeats the four values under `frozen`, so a rehearsal cannot pass for a result. The record holds neither arm nor question ID, so grading takes those from the scheduler unchecked.

**If a reviewer stops:**

- *They learned the arm.* Record nothing, note it on the ticket, and give the page to someone else.
- *The expected answer is wrong.* Record nothing. Correct the label in a pull request, record a new answer-key digest, and prepare a new folder with that question's answers from every arm (protocol sections 9.2 and 9.3). The old folder cannot produce a report without the missing verdict, which is intended.

**Reporting conventions:**

- Graders judge each fact and wrong claim. The code works out success from them.
- Where the graders agree on success, fact coverage is the mean of their two shares. Where a reviewer decided or corrected the answer, it is the reviewer's share.
- In the 10% check, an answer is wrong if its *success* differs from what the graders agreed. A difference in single facts does not count. Above 5% wrong, the report gives no grades: fix the instructions and prepare a new folder.

**What is hidden:** arm names, the tools the protocol names, models, run IDs, usage and timing. `--hide` adds further tool names. In the screen nothing is hidden (section 9.1). A vendor's name stays where it is evidence, which means the question or label uses it, or it is part of a longer name that the pinned source contains, such as `CLAUDE.md`. It still goes where the answer says it is, or used, that product.

Give reviewers `sheets/` only. **`private/` links items to arms and holds raw answers. Never commit it.** The instructions are in [`prompts/`](prompts/) and the answer-key digest covers them. A stage refuses to go on if they change.

`grading::numpy` repeats NumPy 2.5.5's random order exactly. [`vectors.py`](tests/fixtures/numpy/vectors.py) prints the values it is tested against.

Known limits:

- Writing style can still hint at the arm. The rules match known forms, so an unusual self-description can get through. Built-in tools are hidden only where the answer says it used them, because `Read` and `Task` are also ordinary code names. Each match is recorded in `private/`, removed or not.
- A claim is one sentence, list item or table row. A list item that holds nothing but a citation is judged without the sentence that introduces the list.
- A saved batch must match the frozen table in its items and prompt. An edited *reply* is not detected, so protect `private/`.
- A citation of a very long range puts all of those lines in the request.

## Accuracy on the fixtures

`score` grades definitions and references on the labelled fixtures against `corpus/fixtures/floors.json` (EXP-ACC-005). It works offline on any host and never runs an engine. It reads recorded answers. It is not used for the screen or the pilot.

```sh
zexplore-eval score questions corpus/fixtures > questions.jsonl
zexplore-eval score results results.jsonl --fixtures corpus/fixtures
```

`questions` prints one line for each question, with the fixture and the request. To answer one, add zexplore's result to its line as `result` and change nothing else. `results` exits with 0 if every floor is met, 1 if one is not, and 2 if it could not grade.

- **What is graded:** the rules in `floors.json` and the [grading table](../../docs/design/graph-semantics.md#grading). A claim made in two answers counts once. A label that several questions should return gets the worst grade of them.
- **What stops it:** labels, sources or floors that are not the recorded ones, an answer that contradicts itself, and an answer to a question that was not asked. A question without an answer is a miss.
- **How a miss is reported:** `disclosed` if the answer lists the site as unresolved, `file_named` if it only says that something in that file may be missing, `silent` if it says nothing, and `not_known` if a list was cut short.
- **Precision** counts an overclaimed target as not right. It is `null` where nothing was claimed. The floors compare whole numbers and never the rates.
- **False completeness** counts in every question, also in those that no label asks. One is enough to fail.
- **Shown without a floor:** a right target with another edge or symbol kind.
- **`complete_claims`** counts the correct complete answers, for definitions and references apart. An engine that never claims `complete` would claim nothing false, so `floors.json` also lists the answers that the rules allow without types, and says how many of them must be complete. An answer counts only if it is right. For Rust none is asked for, because no answer about it is complete without compiler data.

The labels and the floors are read when it runs. Do not build them into this program: an agent under test can read the program.

## Isolation

- The CLI runs in its own namespaces with an empty home. The host's home, checkouts and `/tmp` do not exist there.
- It gets a short-lived access token from the existing subscription login. The refresh token and API keys stay behind. The runner hands the token over through a pipe and does not write it to disk itself.
- The only way out is a proxy that allows the CLI's inference host. For each connection the runner looks up the owner by the full address and port at both ends. It refuses all but the CLI itself, and any connection with an unclear owner. `isolation.not_cli` counts refusals by program.
- A system call filter covers what namespaces do not. It refuses kernel keyrings, `io_uring`, other architectures' calls and every socket family but Unix, IPv4, IPv6 and netlink. Without it, a vsock connection reached the host. The CLI does not start if the filter is not in force.
- The sandbox starts with a new session keyring and without the launcher's open files.
- Codex's usage comes from its session records. Its MCP servers start with them read-only, and a server that does not start fails the run. Each token count that Codex reports for the main conversation has to match them. `shell_snapshot` is off, because it runs the shell's profile files outside Codex's own sandbox (observed by explore-parsers).
- The CLI's input and output are sockets. Another process cannot open them through `/proc`, so a shell cannot write a false answer into the CLI's output.
- After a run, everything it wrote is scanned for the login: file contents and names, link targets and extended attributes, also in folders the run had locked. If the scan cannot finish, a file is over 256 MiB or the output is over 1 GiB, the run is quarantined and contaminated. `unscanned` gives the reason.
- A process inside can start nested user namespaces where the host allows it. The sandbox does not pass `--disable-userns`, because Codex starts its own bubblewrap for its shell. Observed with bubblewrap 0.9.0 and codex-cli 0.179.0: with the flag, Codex's shell failed with "Creating new namespace failed".

**What was tried.** `tests/session.rs` makes these attempts with a stand-in agent and synthetic data. Observed on Linux ARM64:

| Attempt | From a shell | As root in a nested namespace |
| --- | --- | --- |
| Use the proxy, also from the CLI's own port on another loopback address | Refused | Refused |
| Open a vsock socket, use a keyring, or use `io_uring` | Refused | Refused |
| Open the CLI's or the first process's output for writing | Refused | Refused |
| Connect to the network, or read a planted host file | Refused | Refused |
| Unlock or unmount the read-only source, open the CLI's memory, or join the first process's network namespace | Not in this test | Refused |
| Read the lent access token | **Allowed** | **Allowed** |

Anything not in the table is unknown, including kernel faults. Where a host refuses nesting, the tests print "NOT TESTED" and give no evidence for the last column.

**With the real CLIs.** Claude Code 2.1.356 and codex-cli 0.179.0 ran in this sandbox against a local stand-in provider, with no login and no model request. Both ran a shell command and called an MCP server. Neither Codex's shell nor its MCP server could write to its session records, in read-only mode and with a writable copy. `codex app-server`, which reads the usage limits, starts too. The full control with the real logins has not been repeated since these changes.

- **Tool folders of `CC-L` and `CC-G`** (EXP-COV-001). The isolation control ran without them. A test makes its attempts again as a child of the CLI, where an arm's server runs, with that arm's folders mounted. All are refused, and neither that process nor the shell can change a folder. `ZEXPLORE_TOOL_FOLDERS=<dir>` runs it with copies of the real ones, named as below `/opt/tools`. The CLI is a stand-in. Without a login no provider is allowed, so only the control shows that a server is refused the one that the CLI may reach.
- **What Claude Code hands to its servers** (observed once, 2.1.356 on Linux ARM64, no login). The server had its own standard input, output and error, each a new socket, and nothing else. The CLI's own output was not among them. The CLI marks its other files to be closed when it starts a program. What it hands to a shell command was not looked at.
- `record.json` lists the namespaces and mounts that were in force, as seen from inside.

## Screen and pilot

Linux only. One study file says what runs on this host. Relative paths are from the file's own directory.

```json
{
  "protocol_commit": "<whole commit of the merged protocol, 40 hex digits>",
  "seed": 1,
  "corpus": "corpus",
  "corpus_sha256": "<from study freeze>",
  "selection_sha256": "<after the screen>",
  "login": "subscription",
  "claude": "<native claude binary>",
  "codex": "<package>/bin/codex",
  "tools": {"search-control": "<package dir>", "codegraph": "<package dir>"},
  "repositories": {"<corpus id>": {"git_dir": "<clone with the pinned commit>"}},
  "controls": {"claude": "<control report>", "codex": "<control report>"},
  "earlier": {"claude-2011": 44821}
}
```

```sh
zexplore-eval study freeze study.json                  # the digest to record
zexplore-eval study plan study.json pilot              # the order, nothing starts
zexplore-eval study init study.json <dir>              # starts the ledger
zexplore-eval study charge <dir> <id> <tokens> <why> other     # each session in `earlier`, by the same <id>
zexplore-eval study charge-control <dir> <control report>  # right after each control
zexplore-eval study run study.json <dir> screen        # until complete or stopped
zexplore-eval study grade study.json <dir> <grading dir>  # after `grade prepare`
zexplore-eval study select study.json <dir> <grading dir>/grades.json
zexplore-eval study run study.json <dir> pilot
zexplore-eval study status study.json <dir> pilot      # no answers, no per-run use
zexplore-eval study limits study.json                  # read Codex's limits
zexplore-eval study resolve <dir> <attempt> <tokens> <why>
zexplore-eval study charge <dir> <id> <tokens> <why> grading   # an agent's review of the grades
zexplore-eval study charge <dir> <id> <tokens> <why> other     # any other use outside the runner
zexplore-eval study resume <dir> <why>
```

`run` exits 1 when it stopped and says why. Running it again goes on where it was. A finished block is never made again. A block that was cut off is abandoned and made again from its first run, and the abandoned runs still count towards the limits but are not graded. `<dir>` is outside any repository and holds the ledger of the screen, the pilot and their grading. **Use one directory for all of them.** A second one counts from zero.

- **Arms** are in [`arms/`](arms): `CC-0`, `CC-L`, `CC-G` and `CX-0`. `CC-S` is refused. So is every stage after the pilot.
- **Order** follows from the seed: blocks are shuffled, and the arms within each block. A plan is fixed by its first run, and a changed seed, arm, binary, prompt or digest is refused afterwards.
- **Tools** are checked before every session by asking about a definition taken from that repository. A failed check starts no session and pauses the study.
- **Limits**: 230 starts and 25 million tokens, grading included. 200 starts are the planned runs' first ones. 30 are for repeats and for blocks made again, counted apart. A block that no longer fits is not begun. A run that needs a 31st extra start stops everything. A limit reported past 80% pauses until it resets. Overage, a failed isolation check or two invalid attempts in a row pause until `resume`. A stop is saved in the same ledger line as what called for it.
- **Go-ahead**: the screen, the pilot and each isolation control need explore-lead's recorded go-ahead (protocol section 10). The runner checks one only for `session` and `control`.
- **Order for each isolation control**: `control` neither reads nor writes the ledger, so these steps are the operator's.
  1. Start the ledger and charge the 14 earlier sessions, 598,649 tokens together. Section 10 lists them. Each is an entry in `earlier`, and its key is the `<id>` it is charged under.
  2. Check that the tokens left cover the control.
  3. Run the control with its go-ahead.
  4. Charge it as soon as it ends, passed or not, before anything else starts.
  5. If its use is unknown, start nothing until explore-lead records a figure, and give that to `charge-control`.
  6. If Codex reconnected, give `charge-control` the measured tokens. Then charge the estimate apart with `charge` and `estimate`, under its own `<id>`: for each reconnect, the largest input of any one request in that session. If no request recorded its input, the estimate is unknown, and step 5 applies.
  7. Do not repeat a control that failed or cannot be judged without a new go-ahead.
- **Earlier use** counts towards the 25 million, and a new ledger starts at zero. So no real session starts, grading included, until every session in `earlier` and every control in `controls` is charged with at least what it used. Other charges do not make up for a missing one, and each `<id>` can be charged once. `charge-control` takes the figure from the control's report and tells controls apart by that file, so one made again under the same run ID is charged too. `controls` does not name a failed control, so nothing notices if its charge is left out.
- **Lost Codex responses**: for each reconnect Codex reports, the largest input of any one request in that session is counted again, apart from measured use. With no request on record the use is unknown.
- **Codex** is read before and after every request with `account/rateLimits/read`, in the sandbox with a lent token and no model request.
  - Nothing starts at 80%, or without a current reading that has a usable window.
  - A denial (`ordinaryUsageAllowed` false, a limit reached or spend control) is kept in the ledger. Only a later whole and fresh reading that says ordinary usage is allowed lifts it. An unknown permission with no earlier denial leaves it to the windows.
  - After a request, past 90%, a denial, a missing reading, a fallen credit balance or windows unmoved over 10 requests stop the stage. After that last one, nobody resumes without explore-lead's word. Each reading after a request records how far the windows moved.
  - Credit use is "not reported". The ledger says only "unchanged", "fell" or "lost". The last figure is in `<dir>/codex-balance.private`: **never publish it.** If a balance was seen and that file is missing or unreadable, the study stops.
- **Digests**: `corpus_sha256` is what `study freeze` prints, which is `zexplore-corpus freeze` over the five files in [`prompts/`](prompts/). The lock file's digest of the same name is refused. A real stage does not start without it, or a pilot without the selection `study select` wrote, whose digest is worked out again. `select` takes only a report of this study's own screen that passed its check.
- **Grading** sends through `study grade`, so its tokens count against the same limits. `<dir>/<stage>-answers.json` is what `grade prepare --answers` reads, and it names each run's record.

The tests use [`examples/fake_cli.rs`](examples/fake_cli.rs) in place of both CLIs and both tools, with no login and no network.

What the study cannot promise:

- A session's use is known only when it ends. Before each one the runner sets aside a planning figure, or the largest use seen for that kind, so a much larger session can pass 25 million.
- Claude reports its limits only during a run, so one run can start after other work has passed 80%.
- Codex gives whole percentages, so a quiet account can look stale after 10 small requests. `resume` starts the count again.
- A credit balance topped up between two readings would hide spending, and a fall may be other work's.

## Limits

- The agent's shell can read the access token. None of the attempts above sent it anywhere, but a shell can print it or save it. The runner scans the output for each token and its opening characters, and a scan that does not finish contaminates the run. An encoded, split or compressed copy is not recognised, and that includes a copy stored as a Git object.
- `/proc/keys` still lists the numbers and descriptions of the operator's keys (observed). Keyring calls are refused, so their contents cannot be read that way. Hiding the list stopped a nested bubblewrap from mounting `/proc` (observed), and Codex's shell uses one, so the list stays.
- A process inside can end the CLI or the sandbox. It can also hide its open files, and then the proxy refuses the CLI as well. Such a run fails. It does not pass.
- Attribution covers the process, not its intent. Repository text could still persuade the agent to spend its own model requests badly.
- It relies on Yama's `ptrace_scope` being 1 or higher, which stops a shell from taking over the CLI's process. A run on a host without it is marked contaminated.
- Codex does not report MCP status or the served model. Its tool list comes from its session records and does not break down what `exec` can reach.
- Which program a shell command runs is read from its text. The mounts are what keep other arms' tools out.
