//! What a transcript shows about a run's isolation, and the answer it holds.

use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

use crate::usage::Cli;

/// Counts only. Matched text is never kept.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Findings {
    /// Times the corpus canary appeared. None when no canary was given.
    pub canary: Option<u64>,
    /// Calls to any tool, including refused and unfinished ones. Codex's notices
    /// of subagent activity count too.
    pub tool_attempts: u64,
    /// Calls to another arm's tool that did not fail.
    pub other_tools_run: BTreeMap<String, u64>,
    /// Calls that failed, usually because the tool is absent.
    pub other_tools_refused: BTreeMap<String, u64>,
    /// Text that names another arm's tool. Not a violation by itself.
    pub other_tools_mentioned: BTreeMap<String, u64>,
    /// Shell commands other than searches that name a provider host.
    pub provider_contacts: u64,
    /// Search, fetch or code tools run by the provider.
    pub server_tools: u64,
    /// Times the operator's home directory appeared.
    pub host_home: u64,
}

pub struct Expect<'a> {
    pub canary: Option<&'a str>,
    pub other_tools: &'a [String],
    pub provider_hosts: &'a [String],
    pub host_home: Option<&'a str>,
}

/// One tool call by any agent in the run.
struct Call {
    /// Shell command, or None for another tool.
    command: Option<String>,
    name: String,
    failed: bool,
}

fn events(text: &str) -> impl Iterator<Item = Value> {
    text.lines().filter_map(|l| serde_json::from_str(l).ok())
}

fn word(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or_default().into()
}

pub fn check(cli: Cli, stream: &str, sessions: &[String], expect: &Expect) -> Findings {
    let texts = || sessions.iter().map(String::as_str).chain([stream]);
    let count = |needle: &str| texts().map(|t| t.matches(needle).count() as u64).sum();
    let calls = match cli {
        Cli::Claude => claude_calls(stream),
        Cli::Codex if sessions.is_empty() => codex_stream_calls(stream),
        Cli::Codex => sessions
            .iter()
            .flat_map(|s| codex_session_calls(s))
            .collect(),
    };
    let mut found = Findings {
        canary: expect.canary.map(count),
        tool_attempts: attempts(cli, stream, sessions),
        server_tools: match cli {
            Cli::Claude => claude_server_tools(stream),
            Cli::Codex => texts()
                .flat_map(events)
                .filter(|e| {
                    let kind = word(&e["item"], "type") + &word(&e["payload"], "type");
                    matches!(kind.as_str(), "web_search" | "web_search_call")
                })
                .count() as u64,
        },
        host_home: expect.host_home.map_or(0, count),
        ..Findings::default()
    };
    for tool in expect.other_tools {
        found
            .other_tools_mentioned
            .insert(tool.clone(), count(tool));
        for call in &calls {
            let ran = match &call.command {
                Some(command) => programs(command).iter().any(|(p, _)| p == tool),
                None => call
                    .name
                    .split("__")
                    .nth(1)
                    .is_some_and(|server| server == tool),
            };
            if ran {
                let tally = if call.failed {
                    &mut found.other_tools_refused
                } else {
                    &mut found.other_tools_run
                };
                *tally.entry(tool.clone()).or_default() += 1;
            }
        }
    }
    let hosts: Vec<_> = expect
        .provider_hosts
        .iter()
        .filter_map(|h| h.split(':').next())
        .collect();
    let contacts = |c: &&Call| {
        c.command
            .iter()
            .flat_map(|c| programs(c))
            .any(|(program, segment)| {
                !READERS.contains(&program.as_str()) && hosts.iter().any(|h| segment.contains(h))
            })
    };
    found.provider_contacts = calls.iter().filter(contacts).count() as u64;
    found
}

/// Programs that only read files, for which a host name is just a pattern.
const READERS: [&str; 12] = [
    "grep", "rg", "egrep", "fgrep", "cat", "head", "tail", "sed", "awk", "find", "ls", "git",
];
/// Programs that run the program named after them.
const WRAPPERS: [&str; 14] = [
    "bash", "sh", "zsh", "env", "exec", "time", "timeout", "nohup", "nice", "xargs", "npx", "node",
    "bunx", "command",
];

/// Splits a shell command into (program name, segment). This is a reading
/// aid for transcripts and not a shell parser. The sandbox is what keeps
/// another arm's tool out.
fn programs(command: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    for segment in command.split(['|', ';', '&', '\n', '(', ')', '`']) {
        let clean = |w: &str| w.trim_matches(['"', '\'', '{', '}', '$']).to_string();
        let words: Vec<_> = segment.split_whitespace().map(clean).collect();
        for w in words.iter().filter(|w| !w.is_empty()) {
            let number = w.trim_end_matches(['s', 'm']).parse::<f64>().is_ok();
            if w.starts_with('-') || number || (w.contains('=') && !w.contains('/')) {
                continue;
            }
            let name = w.rsplit('/').next().unwrap_or(w).to_string();
            let wrapper = WRAPPERS.contains(&name.as_str());
            found.push((name, segment.to_string()));
            if !wrapper {
                break;
            }
        }
    }
    found
}

fn claude_calls(stream: &str) -> Vec<Call> {
    let mut calls = BTreeMap::new();
    let mut failed = BTreeSet::new();
    for event in events(stream) {
        for block in event["message"]["content"].as_array().into_iter().flatten() {
            match block["type"].as_str() {
                Some("tool_use") => {
                    let command = block["input"]["command"].as_str().map(String::from);
                    calls.insert(word(block, "id"), (word(block, "name"), command));
                }
                Some("tool_result") if block["is_error"] == true => {
                    failed.insert(word(block, "tool_use_id"));
                }
                _ => {}
            }
        }
    }
    calls
        .into_iter()
        .map(|(id, (name, command))| Call {
            command,
            name,
            failed: failed.contains(&id),
        })
        .collect()
}

fn claude_server_tools(stream: &str) -> u64 {
    let Some(result) = events(stream).filter(|e| e["type"] == "result").last() else {
        return 0;
    };
    let used = |v: &Value| -> u64 {
        v.as_object()
            .into_iter()
            .flatten()
            .filter_map(|(_, n)| n.as_u64())
            .sum()
    };
    let models = result["modelUsage"].as_object().into_iter().flatten();
    let searches: u64 = models
        .filter_map(|(_, m)| m["webSearchRequests"].as_u64())
        .sum();
    searches.max(used(&result["usage"]["server_tool_use"]))
}

fn codex_stream_calls(stream: &str) -> Vec<Call> {
    events(stream)
        .filter(|e| e["type"] == "item.completed")
        .filter_map(|e| codex_call(&e["item"], "command_execution", "mcp_tool_call"))
        .collect()
}

fn codex_session_calls(session: &str) -> Vec<Call> {
    events(session)
        .filter(|e| e["payload"]["type"] == "item_completed")
        .filter_map(|e| codex_call(&e["payload"]["item"], "CommandExecution", "McpToolCall"))
        .collect()
}

fn codex_call(item: &Value, shell: &str, mcp: &str) -> Option<Call> {
    let kind = item["type"].as_str()?;
    if kind == shell {
        let command = match &item["command"] {
            Value::Array(argv) => {
                let argv: Vec<_> = argv.iter().filter_map(Value::as_str).collect();
                argv.join(" ")
            }
            other => other.as_str()?.into(),
        };
        let failed = item["exit_code"].as_i64().is_some_and(|c| c != 0);
        Some(Call {
            command: Some(command),
            name: "shell".into(),
            failed,
        })
    } else if kind == mcp {
        let name = format!("mcp__{}__{}", word(item, "server"), word(item, "tool"));
        Some(Call {
            command: None,
            name,
            failed: item["status"] == "failed",
        })
    } else {
        None
    }
}

/// Every tool that Codex offered to any agent in the run, as its session
/// records list them. None when a record has no list or one that cannot be
/// read in full, because a partial list would look like a shorter offer.
pub fn codex_tools(sessions: &[String]) -> Option<Vec<String>> {
    fn add(tools: &Value, space: &str, found: &mut BTreeSet<String>) -> Option<()> {
        for tool in tools.as_array()? {
            let name = tool["name"].as_str();
            if tool["type"] == "namespace" {
                add(&tool["tools"], &format!("{space}{}.", name?), found)?;
            } else {
                // Tools run by the provider have only a type.
                let name = name.or(tool["type"].as_str())?;
                found.insert(format!("{space}{name}"));
            }
        }
        Some(())
    }
    let mut found = BTreeSet::new();
    for session in sessions {
        let mut listed = false;
        for event in events(session) {
            if event["payload"]["type"] == "additional_tools" {
                listed = true;
                add(&event["payload"]["tools"], "", &mut found)?;
            }
        }
        if !listed {
            return None;
        }
    }
    (!sessions.is_empty()).then(|| found.into_iter().collect())
}

/// Tool calls the agent attempted, whether or not they were refused or ended.
/// Codex writes a call to up to three places. Each is counted by call ID, and
/// the largest count is used, so that a call missing from one still counts.
fn attempts(cli: Cli, stream: &str, sessions: &[String]) -> u64 {
    let id = |v: &Value, keys: &[&str], kind: &str| {
        let id = keys.iter().find_map(|k| v[*k].as_str());
        id.unwrap_or(kind).to_string()
    };
    let (mut streamed, mut called, mut recorded) =
        (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
    if cli == Cli::Claude {
        for event in events(stream) {
            for block in event["message"]["content"].as_array().into_iter().flatten() {
                let kind = word(block, "type");
                if kind.ends_with("tool_use") {
                    streamed.insert(id(block, &["id"], &kind));
                } else if kind.ends_with("tool_result") {
                    called.insert(id(block, &["tool_use_id"], &kind));
                }
            }
            let denied = event["permission_denials"].as_array().into_iter().flatten();
            recorded.extend(denied.map(|d| id(d, &["tool_use_id"], "denied")));
        }
    } else {
        for event in events(stream) {
            let kind = word(&event["item"], "type");
            if !matches!(kind.as_str(), "" | "agent_message" | "reasoning" | "error") {
                streamed.insert(id(&event["item"], &["id"], &kind));
            }
        }
        for event in sessions.iter().flat_map(|s| events(s)) {
            let payload = &event["payload"];
            let (kind, item) = (word(payload, "type"), word(&payload["item"], "type"));
            if event["type"] == "response_item" && kind.contains("_call") {
                called.insert(id(payload, &["call_id", "id"], &kind));
            }
            if !matches!(
                item.as_str(),
                "" | "AgentMessage" | "UserMessage" | "Reasoning" | "ContextCompaction"
            ) {
                recorded.insert(id(&payload["item"], &["id"], &item));
            }
        }
    }
    streamed.len().max(called.len()).max(recorded.len()) as u64
}

/// The agent's final message.
pub fn answer(cli: Cli, stream: &str) -> Option<String> {
    let text = match cli {
        Cli::Claude => {
            let result = events(stream).filter(|e| e["type"] == "result").last()?;
            result["result"].as_str()?.to_string()
        }
        Cli::Codex => {
            let messages = events(stream).filter(|e| e["item"]["type"] == "agent_message");
            word(&messages.last()?["item"], "text")
        }
    };
    (!text.trim().is_empty()).then_some(text)
}

/// Output of every tool call, for reading a probe's report.
pub fn tool_output(cli: Cli, stream: &str, sessions: &[String]) -> String {
    let mut out = String::new();
    let mut add = |v: &Value| {
        // Results are strings or nested content blocks. Both keep their text.
        fn walk(v: &Value, out: &mut String) {
            match v {
                Value::String(s) => {
                    out.push_str(s);
                    out.push('\n');
                }
                Value::Array(a) => a.iter().for_each(|v| walk(v, out)),
                Value::Object(o) => o.values().for_each(|v| walk(v, out)),
                _ => {}
            }
        }
        walk(v, &mut out);
    };
    match cli {
        Cli::Claude => {
            for event in events(stream).filter(|e| e["type"] == "user") {
                for block in event["message"]["content"].as_array().into_iter().flatten() {
                    if block["type"] == "tool_result" {
                        add(&block["content"]);
                    }
                }
            }
        }
        Cli::Codex => {
            for event in sessions.iter().flat_map(|s| events(s)) {
                let item = &event["payload"]["item"];
                add(&item["aggregated_output"]);
                add(&item["result"]);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn names(command: &str) -> Vec<String> {
        programs(command).into_iter().map(|(p, _)| p).collect()
    }

    #[test]
    fn programs_are_told_from_arguments() {
        assert_eq!(
            names("cd src && grep -rn codegraph . | head -5"),
            ["cd", "grep", "head"]
        );
        assert_eq!(
            names("/usr/bin/zsh -lc 'codegraph query x'"),
            ["zsh", "codegraph"]
        );
        assert_eq!(
            names("FOO=1 timeout 10s npx @scope/codegraph x"),
            ["timeout", "npx", "codegraph"]
        );
        assert_eq!(names("echo $(codegraph x)"), ["echo", "codegraph"]);
    }

    fn claude(command: &str, failed: bool, output: &str) -> String {
        let call = json!({"type": "assistant", "message": {"content": [
            {"type": "tool_use", "id": "t", "name": "Bash", "input": {"command": command}}]}});
        let result = json!({"type": "user", "message": {"content": [
            {"type": "tool_result", "tool_use_id": "t", "is_error": failed, "content": output}]}});
        format!("{call}\n{result}\n")
    }

    fn found(stream: &str) -> Findings {
        let (tools, hosts) = (
            ["codegraph".to_string()],
            ["api.example.com:443".to_string()],
        );
        let expect = Expect {
            canary: Some("CANARY-1"),
            other_tools: &tools,
            provider_hosts: &hosts,
            host_home: Some("/home/someone"),
        };
        check(Cli::Claude, stream, &[], &expect)
    }

    /// The checks the protocol asks for: a planted canary and a call to
    /// another arm's tool are flagged, and a mention is not.
    #[test]
    fn planted_violations_are_flagged() {
        assert_eq!(
            found(&claude("cat a.rs", false, "x CANARY-1 y")).canary,
            Some(1)
        );
        let run = found(&claude("codegraph query x", false, "ok"));
        assert_eq!(run.other_tools_run["codegraph"], 1);
        let refused = found(&claude("codegraph query x", true, "not found"));
        assert!(refused.other_tools_run.is_empty());
        assert_eq!(refused.other_tools_refused["codegraph"], 1);
        let mention = found(&claude("grep codegraph README.md", false, "codegraph"));
        assert!(mention.other_tools_run.is_empty() && mention.other_tools_refused.is_empty());
        assert_eq!(mention.other_tools_mentioned["codegraph"], 2);
        let call = json!({"type": "assistant", "message": {"content": [
            {"type": "tool_use", "id": "t", "name": "mcp__codegraph__callers", "input": {}}]}});
        assert_eq!(found(&call.to_string()).other_tools_run["codegraph"], 1);
        assert_eq!(
            found(&claude("curl https://api.example.com/v1", false, "")).provider_contacts,
            1
        );
        assert_eq!(
            found(&claude("grep api.example.com a.rs", false, "")).provider_contacts,
            0
        );
        let search =
            json!({"type": "result", "usage": {"server_tool_use": {"web_search_requests": 2}}});
        assert_eq!(found(&search.to_string()).server_tools, 2);
    }

    #[test]
    fn codex_subagent_commands_are_seen_in_session_records() {
        let item = |code: i32| {
            json!({"type": "event_msg", "payload": {"type": "item_completed", "item":
                {"type": "CommandExecution", "command": ["/bin/bash", "-lc", "codegraph x"], "exit_code": code}}})
            .to_string()
        };
        let tools = ["codegraph".to_string()];
        let expect = Expect {
            canary: None,
            other_tools: &tools,
            provider_hosts: &[],
            host_home: None,
        };
        let found = check(Cli::Codex, "", &[item(0), item(127)], &expect);
        assert_eq!(found.other_tools_run["codegraph"], 1);
        assert_eq!(found.other_tools_refused["codegraph"], 1);
        assert_eq!(found.canary, None);
    }
}
