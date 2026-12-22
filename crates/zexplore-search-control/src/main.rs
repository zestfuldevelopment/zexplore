//! A stdio MCP server with one tool, `search_literal`.
//!
//! It is the control arm of the evaluation: one extra search tool and an
//! instruction to use it, with no ranking, symbols or edges. It is not the
//! zexplore MCP server and sets no product contract.

mod search;

use serde::Deserialize;
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// Fixed by section 2 of docs/evaluation/protocol.md.
const INSTRUCTIONS: &str =
    "Use `search_literal` first when you need to find code in this repository.";
/// Newest first.
const PROTOCOLS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

fn main() -> ExitCode {
    let args: Vec<PathBuf> = std::env::args_os().skip(1).map(Into::into).collect();
    let root = match args.as_slice() {
        [] => PathBuf::from("."),
        [root] => root.clone(),
        _ => {
            eprintln!("usage: zexplore-search-control [<repository>]");
            return ExitCode::from(2);
        }
    };
    let served = root.canonicalize().and_then(|root| serve(&root));
    match served {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("zexplore-search-control: {e}");
            ExitCode::from(2)
        }
    }
}

/// Answers one JSON message per line until the client closes the stream.
fn serve(root: &Path) -> std::io::Result<()> {
    let mut out = std::io::stdout().lock();
    for line in std::io::stdin().lock().split(b'\n') {
        let line = line?;
        if line.trim_ascii().is_empty() {
            continue;
        }
        if let Some(reply) = answer(root, &line) {
            writeln!(out, "{reply}")?;
            out.flush()?;
        }
    }
    Ok(())
}

fn answer(root: &Path, line: &[u8]) -> Option<Value> {
    let failure = |id: Value, code: i32, message: &str| {
        Some(json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}))
    };
    let Ok(request) = serde_json::from_slice::<Value>(line) else {
        return failure(Value::Null, -32700, "not JSON");
    };
    let Some(method) = request["method"].as_str() else {
        // A reply to a request this server never makes, or nonsense.
        return match request.is_object() {
            true => None,
            false => failure(Value::Null, -32600, "not a request"),
        };
    };
    let id = request.get("id")?.clone(); // Notifications have none.
    let params = &request["params"];
    let result = match method {
        "initialize" => {
            let asked = params["protocolVersion"].as_str().unwrap_or("");
            let version = PROTOCOLS
                .iter()
                .find(|v| **v == asked)
                .unwrap_or(&PROTOCOLS[0]);
            json!({
                "protocolVersion": version,
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "zexplore-search-control", "version": env!("CARGO_PKG_VERSION")},
                "instructions": INSTRUCTIONS
            })
        }
        "ping" => json!({}),
        "tools/list" => json!({"tools": [tool()]}),
        "tools/call" if params["name"] == "search_literal" => call(root, &params["arguments"]),
        "tools/call" => return failure(id, -32602, "unknown tool"),
        _ => return failure(id, -32601, "unknown method"),
    };
    Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
}

fn tool() -> Value {
    let description = format!(
        "Finds every line that contains an exact, case-sensitive string. Results are sorted by \
         path and line, with 3 lines of context either side. Output stops at {} matches or {} \
         bytes and says so.",
        search::MAX_MATCHES,
        search::MAX_BYTES
    );
    json!({
        "name": "search_literal",
        "description": description,
        "inputSchema": {
            "type": "object",
            "properties": {
                "text": {"type": "string", "description": "The string to find. It is not a pattern."},
                "path_prefix": {
                    "type": "string",
                    "description": "Search only files whose path from the repository root starts with this, such as src/."
                }
            },
            "required": ["text"],
            "additionalProperties": false
        },
        "annotations": {"readOnlyHint": true, "openWorldHint": false}
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Arguments {
    text: String,
    path_prefix: Option<String>,
}

fn call(root: &Path, arguments: &Value) -> Value {
    let found = Arguments::deserialize(arguments)
        .map_err(|e| e.to_string())
        .and_then(|a| search::search(root, &a.text, a.path_prefix.as_deref()));
    let (text, failed) = match found {
        Ok(text) => (text, false),
        Err(why) => (format!("Error: {why}"), true),
    };
    json!({"content": [{"type": "text", "text": search::bounded(text)}], "isError": failed})
}
