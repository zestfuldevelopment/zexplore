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

## Sessions

`session` reads a JSON file. Its fields are documented on `Config` in [`src/session.rs`](src/session.rs). A measured run must name the protocol commit, the canary and both frozen corpus digests.

Leave out `manifest` for a session without tools or files, as the closed-book screen and the graders need. The workspace is then empty, `corpus` in the record is an empty string, and any setting that would add a tool or a file is refused. The run is contaminated if the agent calls a tool, even one that is refused, if the CLI offered a tool it should not have, or if the list of tools is missing or cannot be read. `findings.tool_attempts` counts the calls. Codex 0.179 cannot switch off four tools. `exec` and `wait` are refused when called. `request_user_input_async` and `send_message_to_user_async` only write to Codex's own output.

Each run writes `<out>/<run_id>/`:

| File | Contents |
| --- | --- |
| `record.json` | Derived metrics. No prompt, transcript, login or host path, so it can be published. |
| `stdout.jsonl`, `stderr.txt`, `sessions/`, `answer.txt` | Raw output. **Never commit it.** The runner refuses an output directory inside a repository. |
| `workspace/` | The agent's copy of the source |
| `quarantine/` | All of the raw output, if a credential was found in it |

`class` is the protocol's class for the run (section 6) and `problems` says why. In `usage`, null means unknown. Fields named in `not_applicable` are ones the CLI never reports.

## Isolation

- The CLI runs in its own namespaces with an empty home. The host's home, checkouts and `/tmp` do not exist there.
- It gets a short-lived access token from the existing subscription login. The refresh token and API keys stay behind, and nothing is written to disk.
- The only way out is a proxy that allows the CLI's inference host. For each connection the runner looks up the owning process and refuses all but the CLI itself, so shells, MCP servers and further copies of the CLI cannot reach the provider. `isolation.not_cli` counts refusals by program.
- `record.json` lists the namespaces and mounts that were in force, as seen from inside.

## Limits

- The agent's shell can read the access token. It cannot send it anywhere itself, but it could print it. Every output is scanned for each token and its opening characters. An encoded, split or compressed copy is not recognised.
- Attribution covers the process, not its intent. Repository text could still persuade the agent to spend its own model requests badly.
- It relies on Yama's `ptrace_scope` being 1 or higher, which stops a shell from taking over the CLI's process. A run on a host without it is marked contaminated.
- Codex does not report MCP status or the served model. Its tool list comes from its session records and does not break down what `exec` can reach.
- Which program a shell command runs is read from its text. The mounts are what keep other arms' tools out.
