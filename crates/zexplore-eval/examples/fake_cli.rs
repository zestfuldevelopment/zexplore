//! Stands in for both agent CLIs and both added tools in the study tests. The
//! name it is run by decides which. No provider is ever contacted.
//!
//! The prompt steers a session with words such as `FAKE:tokens=9000`:
//! `tokens`, `used` (percent of a usage limit), `overage`, `credits`, `sleep`
//! (seconds), `nousage` and `toolcall`. A file `limits.json` beside `codex`
//! is what its app-server says of the account's limits.

use serde_json::{Value, json};
use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let name = Path::new(&args[0])
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    let version = args.iter().any(|a| a == "--version");
    match name {
        "claude" if version => println!("2.1.356 (Claude Code)"),
        "codex" if version => println!("codex-cli 0.179.0"),
        "claude" => claude(&args),
        "codex" if args.get(1).is_some_and(|a| a == "app-server") => account(),
        "codex" => codex(&args),
        "codegraph" if args.get(1).is_some_and(|a| a == "init") => index(Path::new(&args[2])),
        "codegraph" => serve(Path::new(args.last().unwrap()), true),
        "zexplore-search-control" => serve(Path::new(&args[1]), false),
        other => panic!("no fake is called {other:?}"),
    }
}

struct Orders {
    words: Vec<(String, String)>,
}

impl Orders {
    fn read() -> Self {
        let mut prompt = String::new();
        std::io::stdin().read_to_string(&mut prompt).unwrap();
        let words = prompt
            .split_whitespace()
            .filter_map(|w| w.strip_prefix("FAKE:"))
            .map(|w| {
                let (key, value) = w.split_once('=').unwrap_or((w, ""));
                (key.into(), value.into())
            })
            .collect();
        Self { words }
    }

    fn get(&self, key: &str) -> Option<&str> {
        let word = self.words.iter().find(|(k, _)| k == key);
        word.map(|(_, v)| v.as_str())
    }

    fn number(&self, key: &str, or: u64) -> u64 {
        self.get(key).map_or(or, |v| v.parse().unwrap())
    }
}

fn say(event: &Value) {
    println!("{event}");
    std::io::stdout().flush().unwrap();
}

fn after<'a>(args: &'a [String], flag: &str) -> &'a str {
    let at = args.iter().position(|a| a == flag).unwrap();
    &args[at + 1]
}

fn claude(args: &[String]) {
    let orders = Orders::read();
    let model = after(args, "--model");
    let config: Value = serde_json::from_str(after(args, "--mcp-config")).unwrap();
    let servers: Vec<_> = config["mcpServers"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    let mut tools: Vec<String> = after(args, "--tools")
        .split(',')
        .filter(|t| !t.is_empty())
        .map(String::from)
        .collect();
    tools.extend(servers.iter().map(|s| format!("mcp__{s}__search")));
    let listed: Vec<_> = servers
        .iter()
        .map(|s| json!({"name": s, "status": "connected"}))
        .collect();
    say(
        &json!({"type": "system", "subtype": "init", "tools": tools, "mcp_servers": listed,
        "skills": [], "permissionMode": "dontAsk", "apiKeySource": "none"}),
    );
    let used = orders.number("used", 10) as f64 / 100.0;
    say(
        &json!({"type": "rate_limit_event", "rate_limit_info": {"status": "allowed",
        "rateLimitType": "seven_day", "resetsAt": 4_000_000_000u64,
        "isUsingOverage": orders.get("overage").is_some(),
        "unifiedWindows": {"seven_day": {"utilization": used, "resetsAt": 4_000_000_000u64}}}}),
    );
    let output = 10;
    let input = orders.number("tokens", 1000) - output;
    let usage = json!({"input_tokens": input, "cache_read_input_tokens": 0,
        "cache_creation_input_tokens": 0, "output_tokens": output});
    let mut content = vec![json!({"type": "text", "text": "an answer"})];
    if orders.get("toolcall").is_some() {
        content.push(json!({"type": "tool_use", "id": "t1", "name": "Bash",
            "input": {"command": "true"}}));
    }
    say(&json!({"type": "assistant", "parent_tool_use_id": null,
        "message": {"id": "m1", "model": model, "content": content, "usage": usage}}));
    std::thread::sleep(std::time::Duration::from_secs(orders.number("sleep", 0)));
    if orders.get("nousage").is_some() {
        std::process::exit(1);
    }
    say(
        &json!({"type": "result", "subtype": "success", "is_error": false, "result": "an answer",
        "usage": usage, "total_cost_usd": 0.0, "subagent_stats": {"spawned": 0},
        "modelUsage": {model: {"inputTokens": input, "outputTokens": output,
            "cacheReadInputTokens": 0, "cacheCreationInputTokens": 0}}}),
    );
}

fn codex(args: &[String]) {
    let orders = Orders::read();
    let model = after(args, "--model");
    let output = 10;
    let usage = json!({"input_tokens": orders.number("tokens", 1000) - output,
        "cached_input_tokens": 0, "cache_write_input_tokens": 0, "output_tokens": output,
        "reasoning_output_tokens": 0});
    let fixed = [
        "exec",
        "wait",
        "request_user_input_async",
        "send_message_to_user_async",
    ]
    .map(|n| json!({"type": "function", "name": n}));
    let records = [
        json!({"type": "session_meta", "payload": {"id": "p"}}),
        json!({"type": "response_item", "payload": {"type": "additional_tools",
            "tools": [{"type": "namespace", "name": "functions", "tools": fixed}]}}),
        json!({"type": "token_usage_record", "payload": {"thread_id": "p", "session_id": "p",
            "response_id": "r1", "model": model, "usage": usage}}),
        json!({"type": "event_msg", "payload": {"type": "token_count", "rate_limits": {
            "primary": {"used_percent": orders.number("used", 10), "resets_at": 4_000_000_000u64},
            "credits": {"balance": orders.number("credits", 7).to_string()}}}}),
    ];
    let home = PathBuf::from(std::env::var_os("HOME").unwrap());
    let text: String = records.iter().map(|r| format!("{r}\n")).collect();
    std::fs::write(home.join(".codex/sessions/rollout.jsonl"), text).unwrap();
    say(&json!({"type": "thread.started", "thread_id": "p"}));
    std::thread::sleep(std::time::Duration::from_secs(orders.number("sleep", 0)));
    say(&json!({"type": "item.completed",
        "item": {"id": "i1", "type": "agent_message", "text": "an answer"}}));
    if orders.get("nousage").is_some() {
        std::process::exit(1);
    }
    say(&json!({"type": "turn.completed", "usage": usage}));
}

fn account() {
    let file = std::env::current_exe()
        .unwrap()
        .with_file_name("limits.json");
    let reply = std::fs::read_to_string(file).map_or_else(
        |_| {
            // A live account moves, so the figure follows the clock.
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
            let used = 10 + now.unwrap().as_micros() % 41;
            json!({"ordinaryUsageAllowed": true, "rateLimits": {
                "primary": {"usedPercent": used as u64, "resetsAt": 4_000_000_000u64},
                "credits": {"hasCredits": true, "unlimited": false, "balance": "7"}}})
        },
        |text| serde_json::from_str(&text).unwrap(),
    );
    for line in std::io::stdin().lock().lines() {
        let request: Value = serde_json::from_str(&line.unwrap()).unwrap();
        match request["method"].as_str() {
            Some("initialize") => say(&json!({"id": request["id"], "result": {}})),
            Some("account/rateLimits/read") => {
                say(&json!({"id": request["id"], "result": reply}));
            }
            _ => {}
        }
    }
}

/// Every file below `root` except the index, in path order.
fn files(root: &Path, found: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = std::fs::read_dir(root)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        let hidden = path
            .file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with('.'));
        if path.is_dir() && !hidden {
            files(&path, found);
        } else if path.is_file() && !hidden {
            found.push(path);
        }
    }
}

fn index(root: &Path) {
    let mut found = Vec::new();
    files(root, &mut found);
    std::fs::create_dir(root.join(".codegraph")).unwrap();
    std::fs::write(root.join(".codegraph/count"), found.len().to_string()).unwrap();
}

/// A stdio MCP server. It finds nothing if a file called `broken` is beside it,
/// or, as a graph tool, if the source it serves has no index.
fn serve(root: &Path, graph: bool) {
    let broken = std::env::current_exe()
        .unwrap()
        .with_file_name("broken")
        .exists()
        || (graph && !root.join(".codegraph/count").exists());
    let (tool, argument) = match graph {
        true => ("codegraph_explore", "query"),
        false => ("search_literal", "text"),
    };
    for line in std::io::stdin().lock().lines() {
        let request: Value = serde_json::from_str(&line.unwrap()).unwrap();
        let result = match request["method"].as_str().unwrap_or_default() {
            "initialize" => json!({"protocolVersion": "2025-06-18", "capabilities": {"tools": {}},
                "serverInfo": {"name": "fake", "version": "1.6.7"},
                "instructions": format!("Use {tool} first.")}),
            "tools/list" => json!({"tools": [{"name": tool}]}),
            "tools/call" => {
                let wanted = request["params"]["arguments"][argument].as_str().unwrap();
                let mut found = Vec::new();
                files(root, &mut found);
                let matches: Vec<_> = found
                    .iter()
                    .filter_map(|f| std::fs::read_to_string(f).ok())
                    .flat_map(|text| {
                        let numbered = text.lines().enumerate();
                        let lines = numbered.filter(|(_, l)| l.contains(wanted));
                        lines
                            .map(|(n, l)| format!("{}\t{l}", n + 1))
                            .collect::<Vec<_>>()
                    })
                    .collect();
                let text = match broken {
                    true => format!("Not in the index: {wanted}"),
                    false => matches.join("\n"),
                };
                json!({"content": [{"type": "text", "text": text}], "isError": false})
            }
            _ => continue,
        };
        say(&json!({"jsonrpc": "2.0", "id": request["id"], "result": result}));
    }
}
