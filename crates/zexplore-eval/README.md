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

## Screen and pilot

Linux only. One study file says what runs on this host. Relative paths are from the file's own directory.

```json
{
  "protocol_commit": "<commit of the merged protocol>",
  "seed": 1,
  "corpus": "corpus",
  "corpus_sha256": "<frozen digest>",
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
zexplore-eval study plan study.json pilot              # the order, nothing starts
zexplore-eval study run study.json <dir> screen        # until complete or stopped
zexplore-eval study run study.json <dir> screen codex  # one CLI's screen runs
zexplore-eval study select study.json <dir> grades.json
zexplore-eval study run study.json <dir> pilot
zexplore-eval study status study.json <dir> pilot      # no answers, no per-run use
zexplore-eval study limits study.json                  # read Codex's limits
zexplore-eval study resolve <dir> <attempt> <tokens> <why>
zexplore-eval study charge <dir> <id> <tokens> <why>   # use outside the runner
zexplore-eval study resume <dir> <why>
```

`run` exits 1 when it stopped and says why. Running it again goes on where it was, without repeating a counted run. `<dir>` is outside any repository and holds the ledger of the screen, the pilot and their grading. **Use one directory for all of them.** A second one counts from zero.

- **Arms** are in [`arms/`](arms): `CC-0`, `CC-L`, `CC-G` and `CX-0`. `CC-S` is refused. So is every stage after the pilot.
- **Order** follows from the seed: blocks are shuffled, and the arms within each block. A plan is fixed by its first run, and a changed seed, arm, binary, prompt or digest is refused afterwards.
- **Tools** are checked before every session by asking about a definition taken from that repository. A failed check starts no session and pauses the study.
- **Limits**: 200 runs and 25 million tokens, grading included. A limit reported past 80% pauses until it resets. Overage, a failed isolation check or two invalid attempts in a row pause until `resume`.
- **Codex** is read before and after every request with `account/rateLimits/read`, in the sandbox with a lent token and no model request. Nothing starts at 80%, or without a current reading that says ordinary usage is allowed. Past 90%, a missing reading afterwards or a fallen credit balance stops the stage. Credit use is "not reported".
- **Grading** and the screen ask through the `Sender` trait in [`src/send.rs`](src/send.rs), or `study send`, so their tokens count.

The tests use [`examples/fake_cli.rs`](examples/fake_cli.rs) in place of both CLIs and both tools, with no login and no network.

What the study cannot promise:

- A session's use is known only when it ends. Before each one the runner sets aside a planning figure, or the largest use seen for that kind, so a much larger session can pass 25 million.
- Claude reports its limits only during a run, so one run can start after other work has passed 80%.
- The corpus and selection digests are recorded as given and not recomputed.
- One CLI's screen runs made alone are out of block order.
- A credit balance topped up between two readings would hide spending.

## Limits

- The agent's shell can read the access token. It cannot send it anywhere itself, but it could print it. Every output is scanned for each token and its opening characters. An encoded, split or compressed copy is not recognised.
- Attribution covers the process, not its intent. Repository text could still persuade the agent to spend its own model requests badly.
- It relies on Yama's `ptrace_scope` being 1 or higher, which stops a shell from taking over the CLI's process. A run on a host without it is marked contaminated.
- Codex does not report MCP status or the served model. Its tool list comes from its session records and does not break down what `exec` can reach.
- Which program a shell command runs is read from its text. The mounts are what keep other arms' tools out.
