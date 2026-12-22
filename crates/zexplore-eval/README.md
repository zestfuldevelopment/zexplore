# zexplore-eval

Checks the evaluation fixtures offline and runs isolated agent sessions for the [evaluation protocol](../../docs/evaluation/protocol.md).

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

## Blind grading

`grade` scores recorded answers as sections 4.6 and 9.3 of the protocol require. It never starts a session. The scheduler calls `grading::Folder::run` with its own `Sender`, which also counts the tokens.

1. `grade prepare` freezes the answers into `<dir>/private/table.json`. It hides what shows the arm, gives every item a random ID, and pairs each claim with its cited lines.
2. The scheduler sends the batches. Each reply is saved as it arrives, so a stopped stage goes on where it left off. Both graders score the 20 planted answers first, and one below 18 stops the stage before any real answer is sent.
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
- The only way out is a proxy that allows the CLI's inference host. For each connection the runner looks up the owner by the full address and port at both ends. It refuses all but the CLI itself, and any connection with an unclear owner. `isolation.not_cli` counts refusals by program.
- A system call filter covers what namespaces do not. It refuses kernel keyrings, `io_uring`, other architectures' calls and every socket family but Unix, IPv4, IPv6 and netlink. Without it, a vsock connection reached the host.
- The sandbox starts with a new session keyring and without the launcher's open files.
- The CLI's input and output are sockets. Another process cannot open them through `/proc`, so a shell cannot write a false answer into the CLI's output.
- After a run, everything it wrote is scanned for the login: file contents and names, link targets and extended attributes, also in folders the run had locked. If the scan cannot finish, or a file is over 256 MiB, the run is quarantined and contaminated. `unscanned` gives the reason.
- A process inside can start nested user namespaces where the host allows it. The sandbox does not pass `--disable-userns`, because Codex starts its own bubblewrap for its shell. Observed with bubblewrap 0.9.0 and codex-cli 0.179.0: with the flag, Codex's shell failed with "Creating new namespace failed".

**What was tried.** `tests/session.rs` makes these attempts with a stand-in agent and synthetic data. Observed on Linux ARM64:

| Attempt | From a shell | As root in a nested namespace |
| --- | --- | --- |
| Use the proxy, also from the CLI's own port on another loopback address | Refused | Refused |
| Open a vsock socket, or use a keyring | Refused | Refused |
| Open the CLI's or the first process's output for writing | Refused | Refused |
| Connect to the network, or read a planted host file | Refused | Refused |
| Unlock or unmount the read-only source, open the CLI's memory, or join the first process's network namespace | Not in this test | Refused |
| Read the lent access token | **Allowed** | **Allowed** |

Anything not in the table is unknown, including kernel faults. Where a host refuses nesting, the tests print "NOT TESTED" and give no evidence for the last column.

**With the real CLIs.** Claude Code 2.1.356 and codex-cli 0.179.0 ran in this sandbox against a local stand-in provider, with no login and no model request. Both ran a shell command and called an MCP server. The full control with the real logins has not been repeated since these changes.

- `record.json` lists the namespaces and mounts that were in force, as seen from inside.

## Limits

- The agent's shell can read the access token. None of the attempts above sent it anywhere, but a shell can print it or save it. Every output is scanned for each token and its opening characters. An encoded, split or compressed copy is not recognised, and that includes a copy stored as a Git object.
- An MCP server can add to or change Codex's session records, which the usage comes from. The runner does not detect it. Codex's own shell could not: its sandbox made the records read-only (both observed with codex-cli 0.179.0 in read-only mode).
- `/proc/keys` still lists the numbers and descriptions of the operator's keys (observed). Their contents cannot be read, because keyring calls are refused.
- A process inside can end the CLI or the sandbox. It can also hide its open files, and then the proxy refuses the CLI as well. Such a run fails. It does not pass.
- Attribution covers the process, not its intent. Repository text could still persuade the agent to spend its own model requests badly.
- It relies on Yama's `ptrace_scope` being 1 or higher, which stops a shell from taking over the CLI's process. A run on a host without it is marked contaminated.
- Codex does not report MCP status or the served model. Its tool list comes from its session records and does not break down what `exec` can reach.
- Which program a shell command runs is read from its text. The mounts are what keep other arms' tools out.
