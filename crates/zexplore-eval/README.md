# zexplore-eval

Checks the evaluation fixtures offline, runs isolated agent sessions and schedules the screen and pilot of the [evaluation protocol](../../docs/evaluation/protocol.md).

```sh
# Check bytes, digests, labels and expected answers. No network, no login. Any host.
cargo run -p zexplore-eval -- verify corpus/fixtures/*/manifest.json

# Normalise a recorded event stream. Codex also needs its session records.
cargo run -p zexplore-eval -- usage claude stream.jsonl
cargo run -p zexplore-eval -- usage codex stream.jsonl session-*.jsonl

# Run one session. Linux with bubblewrap only.
cargo run -p zexplore-eval -- session config.json --out /somewhere/outside/any/repository

# Try to break the isolation from a shell, a subagent and an MCP server.
cargo run -p zexplore-eval -- control claude --binary <native binary> --model <name> --run-id <id> --out <dir>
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

Each run writes `<out>/<run_id>/`:

| File | Contents |
| --- | --- |
| `record.json` | Derived metrics. No prompt, transcript, login or host path, so it can be published. |
| `stdout.jsonl`, `stderr.txt`, `sessions/`, `answer.txt` | Raw output. **Never commit it.** The runner refuses an output directory inside a repository. |
| `workspace/` | The agent's copy of the source |
| `quarantine/` | All of the raw output, if a credential was found in it |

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
- **Not kept:** prompts, answers, arguments, session identifiers and local paths. Limits other than an account's named windows are left out.
- **Figures** follow sections 4.2, 4.3 and 6 of the protocol, and [`src/cost.rs`](src/cost.rs) is tested against its worked examples. A figure that lacks a field is unknown, and so is a sum or a rate that needs it. The known part is then shown apart. One from a stopped run is "at least". No rate is given over such a bound.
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

## Isolation

- The CLI runs in its own namespaces with an empty home. The host's home, checkouts and `/tmp` do not exist there.
- It gets a short-lived access token from the existing subscription login. The refresh token and API keys stay behind, and nothing is written to disk.
- The only way out is a proxy that allows the CLI's inference host. For each connection the runner looks up the owning process and refuses all but the CLI itself, so shells, MCP servers and further copies of the CLI cannot reach the provider. `isolation.not_cli` counts refusals by program.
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
  "controls": {"claude": "<control report>", "codex": "<control report>"}
}
```

```sh
zexplore-eval study freeze study.json                  # the digest to record
zexplore-eval study plan study.json pilot              # the order, nothing starts
zexplore-eval study run study.json <dir> screen        # until complete or stopped
zexplore-eval study grade study.json <dir> <grading dir>  # after `grade prepare`
zexplore-eval study select study.json <dir> <grading dir>/grades.json
zexplore-eval study run study.json <dir> pilot
zexplore-eval study status study.json <dir> pilot      # no answers, no per-run use
zexplore-eval study limits study.json                  # read Codex's limits
zexplore-eval study resolve <dir> <attempt> <tokens> <why>
zexplore-eval study charge <dir> <id> <tokens> <why>   # use outside the runner
zexplore-eval study resume <dir> <why>
```

`run` exits 1 when it stopped and says why. Running it again goes on where it was. A finished block is never made again. A block that was cut off is abandoned and made again from its first run, and the abandoned runs still count towards the limits but are not graded. `<dir>` is outside any repository and holds the ledger of the screen, the pilot and their grading. **Use one directory for all of them.** A second one counts from zero.

- **Arms** are in [`arms/`](arms): `CC-0`, `CC-L`, `CC-G` and `CX-0`. `CC-S` is refused. So is every stage after the pilot.
- **Order** follows from the seed: blocks are shuffled, and the arms within each block. A plan is fixed by its first run, and a changed seed, arm, binary, prompt or digest is refused afterwards.
- **Tools** are checked before every session by asking about a definition taken from that repository. A failed check starts no session and pauses the study.
- **Limits**: 230 starts and 25 million tokens, grading included. 200 starts are the planned runs' first ones. 30 are for repeats and for blocks made again, counted apart. A block that no longer fits is not begun. A run that needs a 31st extra start stops everything. A limit reported past 80% pauses until it resets. Overage, a failed isolation check or two invalid attempts in a row pause until `resume`. A stop is saved in the same ledger line as what called for it.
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

- The agent's shell can read the access token. It cannot send it anywhere itself, but it could print it. Every output is scanned for each token and its opening characters. An encoded, split or compressed copy is not recognised.
- Attribution covers the process, not its intent. Repository text could still persuade the agent to spend its own model requests badly.
- It relies on Yama's `ptrace_scope` being 1 or higher, which stops a shell from taking over the CLI's process. A run on a host without it is marked contaminated.
- Codex does not report MCP status or the served model. Its tool list comes from its session records and does not break down what `exec` can reach.
- Which program a shell command runs is read from its text. The mounts are what keep other arms' tools out.
