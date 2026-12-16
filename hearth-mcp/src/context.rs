//! `hearth-mcp context`: serves the user's personal context (~/Hearth/memory.md)
//! over MCP, for apps Hearth doesn't write instruction files for (Cursor,
//! Claude Desktop, Windsurf, VS Code).
//!
//! The file is read fresh for every request, so an edit in Hearth reaches
//! every app at once. It's offered four ways, because apps support different
//! parts of MCP:
//! - the server's `instructions`, which some apps add to the model's prompt;
//! - a `get_personal_context` tool, which models call when they choose to;
//! - a `hearth://personal-context` resource, for apps that let you attach one;
//! - a `personal-context` prompt, which shows up as a slash command in some apps.

use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::path::PathBuf;

const URI: &str = "hearth://personal-context";
const TOOL: &str = "get_personal_context";
const PROMPT: &str = "personal-context";
/// Longer context goes in the tool, not the instructions, so a large file
/// doesn't crowd out everything else the app puts in its prompt.
const INSTRUCTIONS_MAX: usize = 6000;
/// The newest MCP version this server knows; an older one the app asks for is used as asked.
const PROTOCOL: &str = "2025-06-18";
const KNOWN_PROTOCOLS: &[&str] = &["2024-11-05", "2025-03-26", "2025-06-18"];

/// The first line of Hearth's starter template: a file that still holds it
/// has nothing in it yet. Kept in step with TEMPLATE in src-tauri/src/memory.rs.
const TEMPLATE_START: &str = "# About me\n\n- [Your name and role]\n- [Where you work";

fn memory_path() -> PathBuf {
    let home = std::env::var_os("HEARTH_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/"))
                .join("Hearth")
        });
    home.join("memory.md")
}

/// The context, or None when there's nothing written yet.
fn read_context() -> Option<String> {
    let text = std::fs::read_to_string(memory_path()).ok()?;
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.starts_with(TEMPLATE_START) {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn context_text() -> String {
    read_context().unwrap_or_else(|| {
        "The user hasn't written their personal context yet. They can do it in Hearth › Personal context.".into()
    })
}

fn instructions() -> String {
    let Some(context) = read_context() else {
        return format!(
            "Hearth holds the user's personal context, but it's empty for now. The `{TOOL}` tool will return it once they write it."
        );
    };
    let head = "This is the user's personal context, kept in Hearth and shared with every AI app they use. Follow it in this conversation.";
    if context.chars().count() <= INSTRUCTIONS_MAX {
        format!("{head}\n\n{context}")
    } else {
        let cut: String = context.chars().take(INSTRUCTIONS_MAX).collect();
        format!(
            "{head}\n\n{cut}\n\n[This is the start. Call `{TOOL}` for all of it before you answer.]"
        )
    }
}

/// The answer to one request, or None for a notification (no id) that needs none.
pub fn handle(msg: &Value) -> Option<Value> {
    let id = msg.get("id")?.clone();
    let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
    let params = &msg["params"];
    let result = match method {
        "initialize" => {
            let asked = params["protocolVersion"].as_str().unwrap_or(PROTOCOL);
            let version = if KNOWN_PROTOCOLS.contains(&asked) {
                asked
            } else {
                PROTOCOL
            };
            json!({
                "protocolVersion": version,
                "capabilities": { "tools": {}, "resources": {}, "prompts": {} },
                "serverInfo": { "name": "hearth-context", "title": "Hearth personal context", "version": env!("CARGO_PKG_VERSION") },
                "instructions": instructions(),
            })
        }
        "ping" => json!({}),
        "tools/list" => json!({ "tools": [{
            "name": TOOL,
            "title": "Personal context",
            "description": "The user's personal context from Hearth: who they are, how they like to work, their current projects and what never to do. Call this at the start of a conversation, before your first answer, unless it's already in your instructions.",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": { "readOnlyHint": true },
        }]}),
        "tools/call" if params["name"].as_str() == Some(TOOL) => {
            json!({ "content": [{ "type": "text", "text": context_text() }] })
        }
        "tools/call" => return Some(error(id, -32602, "Unknown tool")),
        "resources/list" => json!({ "resources": [{
            "uri": URI,
            "name": "personal-context",
            "title": "Personal context",
            "description": "Who the user is and how they like to work, from Hearth.",
            "mimeType": "text/markdown",
        }]}),
        "resources/templates/list" => json!({ "resourceTemplates": [] }),
        "resources/read" if params["uri"].as_str() == Some(URI) => {
            json!({ "contents": [{ "uri": URI, "mimeType": "text/markdown", "text": context_text() }] })
        }
        "resources/read" => return Some(error(id, -32002, "Resource not found")),
        "prompts/list" => json!({ "prompts": [{
            "name": PROMPT,
            "title": "Personal context",
            "description": "Add your personal context from Hearth to this conversation.",
        }]}),
        "prompts/get" if params["name"].as_str() == Some(PROMPT) => json!({
            "description": "Your personal context from Hearth",
            "messages": [{ "role": "user", "content": { "type": "text", "text": format!(
                "Here's my personal context. Keep it in mind for this conversation.\n\n{}",
                context_text()
            )}}],
        }),
        "prompts/get" => return Some(error(id, -32602, "Unknown prompt")),
        _ => return Some(error(id, -32601, "Method not found")),
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

fn error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

pub fn serve() -> Result<(), String> {
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let Ok(msg) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        // A batch is an array of messages; answer each one that needs it.
        let replies: Vec<Value> = match &msg {
            Value::Array(items) => items.iter().filter_map(handle).collect(),
            m => handle(m).into_iter().collect(),
        };
        for r in replies {
            writeln!(out, "{r}").map_err(|e| e.to_string())?;
        }
        out.flush().map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static HOME: Mutex<()> = Mutex::new(());

    fn with_memory<T>(text: Option<&str>, f: impl FnOnce() -> T) -> T {
        let _g = HOME.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("hearth-context-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        if let Some(t) = text {
            std::fs::write(dir.join("memory.md"), t).unwrap();
        }
        // SAFETY: tests that set HEARTH_HOME hold HOME.
        unsafe { std::env::set_var("HEARTH_HOME", &dir) };
        let out = f();
        let _ = std::fs::remove_dir_all(&dir);
        out
    }

    fn call(method: &str, params: Value) -> Value {
        handle(&json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params})).unwrap()
    }

    #[test]
    fn initialize_puts_the_context_in_the_instructions() {
        with_memory(Some("# About me\n\n- Sam, a designer\n"), || {
            let r = call("initialize", json!({"protocolVersion": "2025-03-26"}));
            assert_eq!(r["result"]["protocolVersion"], "2025-03-26");
            let text = r["result"]["instructions"].as_str().unwrap();
            assert!(text.contains("Sam, a designer"));
            let r = call("initialize", json!({"protocolVersion": "1999-01-01"}));
            assert_eq!(r["result"]["protocolVersion"], PROTOCOL);
        });
    }

    #[test]
    fn tool_resource_and_prompt_return_the_current_file() {
        with_memory(Some("Prefers short answers."), || {
            let tool = call("tools/call", json!({"name": TOOL, "arguments": {}}));
            assert_eq!(tool["result"]["content"][0]["text"], "Prefers short answers.");
            let res = call("resources/read", json!({"uri": URI}));
            assert_eq!(res["result"]["contents"][0]["text"], "Prefers short answers.");
            let p = call("prompts/get", json!({"name": PROMPT}));
            assert!(
                p["result"]["messages"][0]["content"]["text"]
                    .as_str()
                    .unwrap()
                    .ends_with("Prefers short answers.")
            );
            assert!(call("tools/call", json!({"name": "other"}))["error"].is_object());
        });
    }

    #[test]
    fn the_starter_template_counts_as_empty() {
        let template = "# About me\n\n- [Your name and role]\n- [Where you work and what you're building]\n";
        with_memory(Some(template), || {
            assert!(read_context().is_none());
            assert!(context_text().contains("hasn't written"));
        });
        with_memory(None, || assert!(read_context().is_none()));
    }

    #[test]
    fn long_context_is_cut_in_the_instructions_only() {
        let long = "x".repeat(INSTRUCTIONS_MAX + 100);
        with_memory(Some(&long), || {
            let text = instructions();
            assert!(text.contains(&format!("Call `{TOOL}`")));
            assert!(text.len() < long.len() + 400);
            assert_eq!(context_text().len(), long.len());
        });
    }

    #[test]
    fn notifications_get_no_answer() {
        assert!(handle(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"})).is_none());
        assert_eq!(call("nope", json!({}))["error"]["code"], -32601);
    }
}
