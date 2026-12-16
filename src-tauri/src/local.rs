//! Local models through Ollama, with no other agent in between.
//!
//! Hearth talks to the Ollama server on this Mac (`OLLAMA_HOST`, by default
//! http://127.0.0.1:11434). Nothing is sent anywhere else. Unlike the agent
//! CLIs, Ollama doesn't read CLAUDE.md or keep a session, so Hearth passes in
//! the context itself (memory.md, the space's instructions and MEMORY.md), sends
//! the conversation so far with every turn, and runs the tools: listing,
//! reading, searching and (when edits are allowed) writing files in the task's
//! folder, and nowhere else.

use crate::tasks::TaskEvent;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Ollama's own default context is small, and long instructions plus memory
/// would be cut off without a word. This is a floor, not a ceiling: Ollama
/// still fits it to the Mac's memory.
pub const CONTEXT_TOKENS: u32 = 16384;
/// A model that keeps calling tools without answering is stopped here.
const MAX_STEPS: usize = 25;
/// What a tool hands back to the model at most, so one big file can't fill the context.
const MAX_TOOL_OUTPUT: usize = 20_000;
const MAX_LIST: usize = 300;
const MAX_MATCHES: usize = 60;
const SKIP_DIRS: [&str; 5] = [".git", "node_modules", "target", "dist", ".venv"];

/// Where Ollama is listening. Accepts the same forms as `OLLAMA_HOST`:
/// `host:port`, a bare port-less host, or a full URL.
pub fn host() -> String {
    normalize_host(std::env::var("OLLAMA_HOST").ok().as_deref())
}

fn normalize_host(raw: Option<&str>) -> String {
    let raw = raw.map(str::trim).filter(|s| !s.is_empty());
    let Some(raw) = raw else {
        return "http://127.0.0.1:11434".into();
    };
    let with_scheme = if raw.contains("://") {
        raw.to_string()
    } else {
        format!("http://{raw}")
    };
    let (scheme, rest) = with_scheme.split_once("://").unwrap();
    let rest = rest.trim_end_matches('/');
    // Listening on every interface means it can be reached on this one.
    let rest = rest.replacen("0.0.0.0", "127.0.0.1", 1);
    let has_port = rest
        .rsplit_once(':')
        .is_some_and(|(_, p)| p.chars().all(|c| c.is_ascii_digit()));
    if has_port {
        format!("{scheme}://{rest}")
    } else {
        format!("{scheme}://{rest}:11434")
    }
}

fn agent(timeout: Option<Duration>) -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(timeout)
        .user_agent("Hearth/0.1")
        .build()
        .into()
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalModel {
    pub name: String,
    /// "8.0B", as Ollama reports it.
    pub parameters: Option<String>,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalStatus {
    pub running: bool,
    pub host: String,
    pub models: Vec<LocalModel>,
}

fn parse_tags(v: &Value) -> Vec<LocalModel> {
    let mut models: Vec<LocalModel> = v["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| {
            Some(LocalModel {
                name: m["name"].as_str()?.to_string(),
                parameters: m["details"]["parameter_size"].as_str().map(str::to_string),
                size_bytes: m["size"].as_u64().unwrap_or(0),
            })
        })
        .collect();
    models.sort_by(|a, b| a.name.cmp(&b.name));
    models
}

/// Whether Ollama is running, and the models downloaded to it.
pub fn status() -> LocalStatus {
    let host = host();
    let listed = agent(Some(Duration::from_secs(2)))
        .get(format!("{host}/api/tags"))
        .call()
        .ok()
        .filter(|r| r.status().as_u16() == 200)
        .and_then(|mut r| r.body_mut().read_json::<Value>().ok());
    LocalStatus {
        running: listed.is_some(),
        models: listed.as_ref().map(parse_tags).unwrap_or_default(),
        host,
    }
}

/// One earlier message of the conversation, as the UI keeps it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
}

pub struct SpaceContext {
    /// The block the CLIs get in CLAUDE.md and AGENTS.md: instructions and how to use memory.
    pub block: String,
    pub memory: String,
}

pub struct Request {
    pub model: Option<String>,
    pub prompt: String,
    pub history: Vec<ChatMessage>,
    pub cwd: PathBuf,
    pub allow_edits: bool,
    /// memory.md, unless it's still the blank template.
    pub personal_memory: Option<String>,
    pub space: Option<SpaceContext>,
    /// Attached pictures, base64-encoded, for models that can see.
    pub images: Vec<String>,
}

pub fn system_prompt(req: &Request) -> String {
    let mut parts = vec![
        "You are a local assistant running in Hearth on the user's Mac, through Ollama. Everything stays on this computer.".to_string(),
    ];
    if let Some(m) = req
        .personal_memory
        .as_deref()
        .map(str::trim)
        .filter(|m| !m.is_empty())
    {
        parts.push(format!("# About the user (their memory.md)\n\n{m}"));
    }
    if let Some(s) = &req.space {
        parts.push(s.block.clone());
        parts.push(format!("## MEMORY.md as it is now\n\n{}", s.memory.trim()));
    }
    let edits = if req.allow_edits {
        "You can create and change files here with write_file and append_file."
    } else {
        "You can read files here but not change them: this task doesn't allow edits."
    };
    parts.push(format!(
        "# Files\n\nYou're working in {}. Paths you give the tools are relative to it, and you can't reach anything outside it. Look at the files with the tools before answering questions about them. {edits}",
        req.cwd.display()
    ));
    parts.join("\n\n")
}

/* ---------- tools ---------- */

fn tool(name: &str, description: &str, params: Value) -> Value {
    json!({ "type": "function", "function": { "name": name, "description": description, "parameters": params } })
}

pub fn tool_specs(allow_edits: bool) -> Vec<Value> {
    let path = |what: &str| json!({ "type": "string", "description": what });
    let mut tools = vec![
        tool(
            "list_files",
            "List files and folders, up to three levels deep.",
            json!({
                "type": "object",
                "properties": { "path": path("Folder to list, relative to the working folder. Defaults to it.") },
            }),
        ),
        tool(
            "read_file",
            "Read a text file.",
            json!({
                "type": "object",
                "properties": { "path": path("File to read, relative to the working folder.") },
                "required": ["path"],
            }),
        ),
        tool(
            "search_files",
            "Find lines containing some text, in every file under a folder. Not case-sensitive.",
            json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Text to look for." },
                    "path": path("Folder to search, relative to the working folder. Defaults to it."),
                },
                "required": ["query"],
            }),
        ),
    ];
    if allow_edits {
        tools.push(tool("write_file", "Create a file, or replace everything in it.", json!({
            "type": "object",
            "properties": { "path": path("File to write, relative to the working folder."), "content": { "type": "string" } },
            "required": ["path", "content"],
        })));
        tools.push(tool("append_file", "Add text to the end of a file, creating it if needed.", json!({
            "type": "object",
            "properties": { "path": path("File to add to, relative to the working folder."), "content": { "type": "string" } },
            "required": ["path", "content"],
        })));
    }
    tools
}

/// A path the model gave, inside `root`, or why not. Refuses absolute paths,
/// `..`, and symlinks that lead out of the folder.
pub fn resolve(root: &Path, rel: &str) -> Result<PathBuf, String> {
    let rel = rel.trim();
    let rel = if rel.is_empty() { "." } else { rel };
    let p = Path::new(rel);
    if p.is_absolute()
        || p.components()
            .any(|c| matches!(c, Component::ParentDir | Component::Prefix(_)))
    {
        return Err(format!("{rel} is outside the working folder"));
    }
    let root = root
        .canonicalize()
        .map_err(|e| format!("Could not open the working folder: {e}"))?;
    let full = root.join(p);
    // The deepest part that exists decides where the path really goes.
    let mut existing = full.as_path();
    while !existing.exists() {
        existing = existing.parent().unwrap_or(&root);
    }
    let real = existing
        .canonicalize()
        .map_err(|e| format!("Could not open {rel}: {e}"))?;
    if !real.starts_with(&root) {
        return Err(format!("{rel} is outside the working folder"));
    }
    Ok(full)
}

fn shorten(mut text: String) -> String {
    if text.len() > MAX_TOOL_OUTPUT {
        let mut cut = MAX_TOOL_OUTPUT;
        while !text.is_char_boundary(cut) {
            cut -= 1;
        }
        text.truncate(cut);
        text.push_str("\n… (cut off here; read a smaller part or search instead)");
    }
    text
}

fn walk(dir: &Path, depth: usize, max_depth: usize, out: &mut Vec<PathBuf>, limit: usize) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        if out.len() >= limit {
            return;
        }
        let name = e.file_name().to_string_lossy().to_string();
        let path = e.path();
        let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
        if is_dir && (SKIP_DIRS.contains(&name.as_str()) || name.starts_with('.')) {
            continue;
        }
        out.push(path.clone());
        if is_dir && depth + 1 < max_depth {
            walk(&path, depth + 1, max_depth, out, limit);
        }
    }
}

fn str_arg<'a>(args: &'a Value, key: &str) -> &'a str {
    args.get(key).and_then(Value::as_str).unwrap_or("")
}

/// Runs one tool call. Returns the line the UI shows and what the model gets back.
pub fn run_tool(root: &Path, allow_edits: bool, name: &str, args: &Value) -> (String, String) {
    let rel = str_arg(args, "path");
    let shown = if rel.is_empty() {
        ".".to_string()
    } else {
        rel.to_string()
    };
    let label = format!("{name} · {shown}");
    let result = (|| -> Result<String, String> {
        match name {
            "list_files" => {
                let dir = resolve(root, rel)?;
                let mut found = vec![];
                walk(&dir, 0, 3, &mut found, MAX_LIST);
                if found.is_empty() {
                    return Ok("(empty)".into());
                }
                let mut lines: Vec<String> = found
                    .iter()
                    .map(|p| {
                        let r = p.strip_prefix(&dir).unwrap_or(p).display().to_string();
                        if p.is_dir() { format!("{r}/") } else { r }
                    })
                    .collect();
                if found.len() >= MAX_LIST {
                    lines.push(format!("… (stopped at {MAX_LIST} entries)"));
                }
                Ok(lines.join("\n"))
            }
            "read_file" => {
                let path = resolve(root, rel)?;
                let bytes = fs::read(&path).map_err(|e| format!("Could not read {shown}: {e}"))?;
                String::from_utf8(bytes).map_err(|_| format!("{shown} isn't a text file"))
            }
            "search_files" => {
                let query = str_arg(args, "query").to_lowercase();
                if query.is_empty() {
                    return Err("Give some text to search for".into());
                }
                let dir = resolve(root, rel)?;
                let mut files = vec![];
                walk(&dir, 0, 8, &mut files, 5_000);
                let mut hits = vec![];
                'files: for f in files.iter().filter(|f| f.is_file()) {
                    if fs::metadata(f).map(|m| m.len() > 1_000_000).unwrap_or(true) {
                        continue;
                    }
                    let Ok(text) = fs::read_to_string(f) else {
                        continue;
                    };
                    for (i, line) in text.lines().enumerate() {
                        if line.to_lowercase().contains(&query) {
                            let r = f.strip_prefix(&dir).unwrap_or(f).display();
                            hits.push(format!("{r}:{}: {}", i + 1, line.trim()));
                            if hits.len() >= MAX_MATCHES {
                                hits.push(format!("… (stopped at {MAX_MATCHES} matches)"));
                                break 'files;
                            }
                        }
                    }
                }
                Ok(if hits.is_empty() {
                    "No matches.".into()
                } else {
                    hits.join("\n")
                })
            }
            "write_file" | "append_file" if !allow_edits => Err(
                "This task can't change files. The user can allow it with \"Can edit files\"."
                    .into(),
            ),
            "write_file" | "append_file" => {
                if rel.is_empty() {
                    return Err("Give the file's path".into());
                }
                let path = resolve(root, rel)?;
                if path.is_dir() {
                    return Err(format!("{shown} is a folder"));
                }
                if let Some(parent) = path.parent() {
                    fs::create_dir_all(parent)
                        .map_err(|e| format!("Could not create the folder: {e}"))?;
                }
                let content = str_arg(args, "content");
                let text = if name == "append_file" {
                    let existing = fs::read_to_string(&path).unwrap_or_default();
                    let sep = if existing.is_empty() || existing.ends_with('\n') {
                        ""
                    } else {
                        "\n"
                    };
                    format!("{existing}{sep}{content}")
                } else {
                    content.to_string()
                };
                crate::memory::write_atomic(&path, &text)
                    .map_err(|e| format!("Could not write {shown}: {e}"))?;
                Ok(format!("Saved {shown}."))
            }
            other => Err(format!("There's no tool called {other}")),
        }
    })();
    let output = match result {
        Ok(text) => shorten(text),
        Err(e) => format!("Error: {e}"),
    };
    (label, output)
}

/* ---------- the run ---------- */

/// What one streamed reply from Ollama added up to.
#[derive(Debug, Default)]
pub struct Reply {
    pub content: String,
    pub tool_calls: Vec<Value>,
    pub eval_count: Option<u64>,
    pub eval_ns: Option<u64>,
}

/// Reads Ollama's NDJSON stream, passing each piece of text to `on_text` as it arrives.
pub fn read_stream(
    reader: impl BufRead,
    cancel: &AtomicBool,
    mut on_text: impl FnMut(&str),
) -> Result<Reply, String> {
    let mut reply = Reply::default();
    for line in reader.lines() {
        if cancel.load(Ordering::Relaxed) {
            return Err("stopped".into());
        }
        let line = line.map_err(|e| format!("Lost the connection to Ollama: {e}"))?;
        if line.trim().is_empty() {
            continue;
        }
        let v: Value = serde_json::from_str(&line)
            .map_err(|_| format!("Ollama sent something unexpected: {line}"))?;
        if let Some(err) = v["error"].as_str() {
            return Err(err.to_string());
        }
        if let Some(text) = v["message"]["content"].as_str().filter(|t| !t.is_empty()) {
            reply.content.push_str(text);
            on_text(text);
        }
        if let Some(calls) = v["message"]["tool_calls"].as_array() {
            reply.tool_calls.extend(calls.iter().cloned());
        }
        if v["done"].as_bool() == Some(true) {
            reply.eval_count = v["eval_count"].as_u64();
            reply.eval_ns = v["eval_duration"].as_u64();
            break;
        }
    }
    Ok(reply)
}

enum ChatError {
    /// The model has no tool support; answer without tools.
    NoTools,
    Failed {
        kind: &'static str,
        message: String,
    },
}

fn chat(
    http: &ureq::Agent,
    body: &Value,
    cancel: &AtomicBool,
    on_text: impl FnMut(&str),
) -> Result<Reply, ChatError> {
    let host = host();
    let mut res = http
        .post(format!("{host}/api/chat"))
        .send_json(body)
        .map_err(|e| ChatError::Failed {
            kind: "not_installed",
            message: format!(
                "Ollama isn't running at {host}. Open the Ollama app, or run `ollama serve`. ({e})"
            ),
        })?;
    let status = res.status().as_u16();
    if status != 200 {
        let text = res.body_mut().read_to_string().unwrap_or_default();
        let message = serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|v| v["error"].as_str().map(str::to_string))
            .unwrap_or(text);
        if message.contains("does not support tools") {
            return Err(ChatError::NoTools);
        }
        let message = if status == 404 && message.contains("not found") {
            format!("{message}. Download it with `ollama pull`, or pick another model.")
        } else {
            message
        };
        return Err(ChatError::Failed {
            kind: "failed",
            message,
        });
    }
    let reader = BufReader::new(res.body_mut().as_reader());
    read_stream(reader, cancel, on_text).map_err(|message| ChatError::Failed {
        kind: if message == "stopped" {
            "stopped"
        } else {
            "failed"
        },
        message: if message == "stopped" {
            "Stopped.".into()
        } else {
            message
        },
    })
}

/// The model to use: the one asked for, or else the first one downloaded.
fn pick_model(asked: Option<&str>) -> Result<String, String> {
    if let Some(m) = asked.map(str::trim).filter(|m| !m.is_empty()) {
        return Ok(m.to_string());
    }
    let s = status();
    if !s.running {
        return Err(format!(
            "Ollama isn't running at {}. Open the Ollama app, or run `ollama serve`.",
            s.host
        ));
    }
    s.models
        .first()
        .map(|m| m.name.clone())
        .ok_or_else(|| "No models are downloaded in Ollama yet. Get one with `ollama pull`, for example `ollama pull qwen3`.".into())
}

/// Runs a task to the end, sending events as it goes. Stops early when `cancel` is set.
pub fn run(req: Request, cancel: &AtomicBool, emit: &dyn Fn(TaskEvent)) {
    let fail = |kind: &str, message: String| {
        emit(TaskEvent::Failed {
            kind: kind.into(),
            message,
        })
    };
    let model = match pick_model(req.model.as_deref()) {
        Ok(m) => m,
        Err(e) => return fail("not_installed", e),
    };
    if let Err(e) = fs::create_dir_all(&req.cwd) {
        return fail(
            "failed",
            format!("Could not open the folder {}: {e}", req.cwd.display()),
        );
    }

    let mut messages = vec![json!({ "role": "system", "content": system_prompt(&req) })];
    for m in req
        .history
        .iter()
        .filter(|m| m.role == "user" || m.role == "assistant")
    {
        messages.push(json!({ "role": m.role, "content": m.content }));
    }
    let mut last = json!({ "role": "user", "content": req.prompt });
    if !req.images.is_empty() {
        last["images"] = json!(req.images);
    }
    messages.push(last);

    // No overall timeout: a large model on a small Mac can take minutes to answer.
    let http = agent(None);
    let mut tools = tool_specs(req.allow_edits);
    let mut wrote_text = false;
    for _ in 0..MAX_STEPS {
        let mut body = json!({
            "model": model,
            "messages": messages,
            "stream": true,
            "options": { "num_ctx": CONTEXT_TOKENS },
        });
        if !tools.is_empty() {
            body["tools"] = Value::Array(tools.clone());
        }
        let mut first = true;
        let on_text = |t: &str| {
            // Keep text from before and after tool calls apart.
            if first && wrote_text {
                emit(TaskEvent::Text {
                    delta: "\n\n".into(),
                });
            }
            first = false;
            emit(TaskEvent::Text { delta: t.into() });
        };
        let reply = match chat(&http, &body, cancel, on_text) {
            Ok(r) => r,
            Err(ChatError::NoTools) => {
                tools.clear();
                emit(TaskEvent::Tool {
                    label: format!(
                        "{model} can't use tools, so it answered without looking at files"
                    ),
                });
                continue;
            }
            Err(ChatError::Failed { kind, message }) => return fail(kind, message),
        };
        wrote_text |= !reply.content.is_empty();

        if reply.tool_calls.is_empty() {
            if let (Some(n), Some(ns)) = (reply.eval_count, reply.eval_ns.filter(|ns| *ns > 0)) {
                let rate = n as f64 / (ns as f64 / 1e9);
                emit(TaskEvent::Usage {
                    label: format!("{model} · {rate:.0} tokens/s, on this Mac"),
                });
            }
            return emit(TaskEvent::Done { cost_usd: None });
        }

        messages.push(json!({ "role": "assistant", "content": reply.content, "tool_calls": reply.tool_calls }));
        for call in &reply.tool_calls {
            if cancel.load(Ordering::Relaxed) {
                return fail("stopped", "Stopped.".into());
            }
            let name = call["function"]["name"].as_str().unwrap_or_default();
            // Some models send the arguments as a JSON string rather than an object.
            let args = match &call["function"]["arguments"] {
                Value::String(s) => serde_json::from_str(s).unwrap_or(Value::Null),
                v => v.clone(),
            };
            let (label, output) = run_tool(&req.cwd, req.allow_edits, name, &args);
            emit(TaskEvent::Tool { label });
            messages.push(json!({ "role": "tool", "tool_name": name, "content": output }));
        }
    }
    fail(
        "failed",
        format!(
            "{model} kept using tools for {MAX_STEPS} steps without answering, so Hearth stopped it."
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("hearth-local-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn hosts() {
        assert_eq!(normalize_host(None), "http://127.0.0.1:11434");
        assert_eq!(normalize_host(Some("0.0.0.0")), "http://127.0.0.1:11434");
        assert_eq!(
            normalize_host(Some("localhost:9000")),
            "http://localhost:9000"
        );
        assert_eq!(
            normalize_host(Some("https://box.local/")),
            "https://box.local:11434"
        );
    }

    #[test]
    fn lists_downloaded_models() {
        let v = json!({ "models": [
            { "name": "qwen3:8b", "size": 5_200_000_000u64, "details": { "parameter_size": "8.2B" } },
            { "name": "llama3.2:latest", "size": 2_000_000_000u64, "details": {} },
        ]});
        let m = parse_tags(&v);
        assert_eq!(
            m.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(),
            ["llama3.2:latest", "qwen3:8b"]
        );
        assert_eq!(m[1].parameters.as_deref(), Some("8.2B"));
    }

    #[test]
    fn reads_a_streamed_reply_with_tool_calls() {
        let stream = [
            r#"{"message":{"role":"assistant","content":"Let me "},"done":false}"#,
            r#"{"message":{"role":"assistant","content":"look."},"done":false}"#,
            r#"{"message":{"role":"assistant","content":"","tool_calls":[{"function":{"name":"read_file","arguments":{"path":"a.md"}}}]},"done":false}"#,
            r#"{"message":{"role":"assistant","content":""},"done":true,"eval_count":40,"eval_duration":2000000000}"#,
        ]
        .join("\n");
        let mut seen = String::new();
        let r = read_stream(Cursor::new(stream), &AtomicBool::new(false), |t| {
            seen.push_str(t)
        })
        .unwrap();
        assert_eq!(seen, "Let me look.");
        assert_eq!(r.content, "Let me look.");
        assert_eq!(r.tool_calls[0]["function"]["name"], "read_file");
        assert_eq!(r.eval_count, Some(40));
    }

    #[test]
    fn stream_errors_and_stops() {
        let err = read_stream(
            Cursor::new(r#"{"error":"model ran out of memory"}"#),
            &AtomicBool::new(false),
            |_| {},
        );
        assert_eq!(err.unwrap_err(), "model ran out of memory");
        let stopped = read_stream(
            Cursor::new(r#"{"message":{"content":"x"}}"#),
            &AtomicBool::new(true),
            |_| {},
        );
        assert_eq!(stopped.unwrap_err(), "stopped");
    }

    #[test]
    fn tools_stay_inside_the_folder() {
        let root = temp_dir("inside");
        fs::write(root.join("notes.md"), "Plan: run on Tuesday\nrest day\n").unwrap();
        assert!(resolve(&root, "../etc/passwd").is_err());
        assert!(resolve(&root, "/etc/passwd").is_err());
        assert!(resolve(&root, "sub/new.md").is_ok());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("/etc", root.join("out")).unwrap();
            assert!(resolve(&root, "out/passwd").is_err());
        }
        let (_, out) = run_tool(&root, false, "read_file", &json!({ "path": "../secret" }));
        assert!(out.starts_with("Error:"));
    }

    #[test]
    fn list_read_search() {
        let root = temp_dir("lrs");
        fs::create_dir_all(root.join("logs")).unwrap();
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::write(root.join("logs/week1.md"), "Squat 100kg\nBench 70kg\n").unwrap();
        let (label, list) = run_tool(&root, false, "list_files", &json!({}));
        assert_eq!(label, "list_files · .");
        assert!(list.contains("logs/week1.md") && !list.contains(".git"));
        let (_, text) = run_tool(
            &root,
            false,
            "read_file",
            &json!({ "path": "logs/week1.md" }),
        );
        assert!(text.contains("Bench 70kg"));
        let (_, hits) = run_tool(&root, false, "search_files", &json!({ "query": "squat" }));
        assert_eq!(
            hits,
            "week1.md:1: Squat 100kg".replace("week1", "logs/week1")
        );
    }

    #[test]
    fn writes_only_when_allowed() {
        let root = temp_dir("write");
        let (_, refused) = run_tool(
            &root,
            false,
            "write_file",
            &json!({ "path": "a.md", "content": "x" }),
        );
        assert!(refused.contains("can't change files"));
        assert!(!root.join("a.md").exists());

        run_tool(
            &root,
            true,
            "write_file",
            &json!({ "path": "MEMORY.md", "content": "# Memory" }),
        );
        run_tool(
            &root,
            true,
            "append_file",
            &json!({ "path": "MEMORY.md", "content": "- Rest on Sundays\n" }),
        );
        assert_eq!(
            fs::read_to_string(root.join("MEMORY.md")).unwrap(),
            "# Memory\n- Rest on Sundays\n"
        );
        // Read-only runs aren't even offered the write tools.
        assert_eq!(tool_specs(false).len(), 3);
        assert_eq!(tool_specs(true).len(), 5);
    }

    #[test]
    fn the_system_prompt_carries_memory_and_the_space() {
        let req = Request {
            model: None,
            prompt: "hi".into(),
            history: vec![],
            cwd: PathBuf::from("/tmp/space/files"),
            allow_edits: false,
            personal_memory: Some("I'm Ruitao.".into()),
            space: Some(SpaceContext {
                block: "# Space: Gym\n\nThree sessions a week.".into(),
                memory: "- Knee is sore".into(),
            }),
            images: vec![],
        };
        let p = system_prompt(&req);
        assert!(
            p.contains("I'm Ruitao.") && p.contains("# Space: Gym") && p.contains("- Knee is sore")
        );
        assert!(p.contains("can read files here but not change them"));
    }

    /// A stand-in for Ollama: answers each POST /api/chat with the next canned
    /// stream, and keeps the request bodies it got.
    fn fake_ollama(
        replies: Vec<(u16, String)>,
    ) -> (String, std::sync::Arc<std::sync::Mutex<Vec<Value>>>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let seen = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
        let seen_w = seen.clone();
        std::thread::spawn(move || {
            for (status, body) in replies {
                let (mut sock, _) = listener.accept().unwrap();
                let mut buf = vec![];
                let mut chunk = [0u8; 8192];
                // Read headers, then as much body as Content-Length says.
                loop {
                    let n = sock.read(&mut chunk).unwrap();
                    buf.extend_from_slice(&chunk[..n]);
                    let text = String::from_utf8_lossy(&buf).to_string();
                    if let Some(end) = text.find("\r\n\r\n") {
                        let len = text[..end]
                            .lines()
                            .find_map(|l| {
                                l.to_lowercase()
                                    .strip_prefix("content-length:")
                                    .map(|v| v.trim().parse::<usize>().unwrap())
                            })
                            .unwrap_or(0);
                        if buf.len() >= end + 4 + len {
                            let req: Value =
                                serde_json::from_slice(&buf[end + 4..end + 4 + len]).unwrap();
                            seen_w.lock().unwrap().push(req);
                            break;
                        }
                    }
                }
                let reason = if status == 200 { "OK" } else { "Bad Request" };
                let head = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Type: application/x-ndjson\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                sock.write_all(head.as_bytes()).unwrap();
                sock.write_all(body.as_bytes()).unwrap();
            }
        });
        (addr, seen)
    }

    #[test]
    fn a_whole_run_reads_a_file_then_answers() {
        let root = temp_dir("run");
        fs::write(root.join("plan.md"), "Long run on Sunday").unwrap();
        let replies = vec![
            // A model without tool support first, so Hearth retries without tools...
            (400, r#"{"error":"registry.ollama.ai/library/old:latest does not support tools"}"#.to_string()),
            // ...then the model asks for a file and answers.
            (200, [
                r#"{"message":{"role":"assistant","content":"","tool_calls":[{"function":{"name":"read_file","arguments":{"path":"plan.md"}}}]},"done":false}"#,
                r#"{"message":{"role":"assistant","content":""},"done":true}"#,
            ].join("\n")),
            (200, [
                r#"{"message":{"role":"assistant","content":"Your long run "},"done":false}"#,
                r#"{"message":{"role":"assistant","content":"is on Sunday."},"done":false}"#,
                r#"{"message":{"role":"assistant","content":""},"done":true,"eval_count":10,"eval_duration":500000000}"#,
            ].join("\n")),
        ];
        let (addr, seen) = fake_ollama(replies);
        // SAFETY: the only test that sets OLLAMA_HOST.
        unsafe { std::env::set_var("OLLAMA_HOST", &addr) };

        let request = |prompt: &str| Request {
            model: Some("qwen3:8b".into()),
            prompt: prompt.into(),
            history: vec![
                ChatMessage {
                    role: "user".into(),
                    content: "Earlier question".into(),
                },
                ChatMessage {
                    role: "assistant".into(),
                    content: "Earlier answer".into(),
                },
            ],
            cwd: root.clone(),
            allow_edits: false,
            personal_memory: None,
            space: None,
            images: vec![],
        };
        let events = std::sync::Mutex::new(vec![]);
        let collect = |e: TaskEvent| events.lock().unwrap().push(e);

        // A 400 for missing tool support isn't the end: Hearth tries again without tools.
        run(
            request("When is my long run?"),
            &AtomicBool::new(false),
            &collect,
        );
        let events = events.into_inner().unwrap();

        let text: String = events
            .iter()
            .filter_map(|e| match e {
                TaskEvent::Text { delta } => Some(delta.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(text, "Your long run is on Sunday.");
        let labels: Vec<String> = events
            .iter()
            .filter_map(|e| match e {
                TaskEvent::Tool { label } => Some(label.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(
            labels,
            [
                "qwen3:8b can't use tools, so it answered without looking at files",
                "read_file · plan.md"
            ]
        );
        assert!(matches!(events.last(), Some(TaskEvent::Done { .. })));
        assert!(
            events
                .iter()
                .any(|e| matches!(e, TaskEvent::Usage { label } if label.contains("20 tokens/s")))
        );

        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 3);
        // Every request carries the system prompt, the history and a bigger context.
        assert_eq!(seen[0]["messages"][0]["role"], "system");
        assert_eq!(seen[0]["messages"][1]["content"], "Earlier question");
        assert_eq!(seen[0]["options"]["num_ctx"], CONTEXT_TOKENS);
        assert!(seen[0]["tools"].is_array());
        // After "does not support tools", tools are left out.
        assert!(seen[1].get("tools").is_none());
        // The file's text went back to the model as a tool message.
        let last = seen[2]["messages"]
            .as_array()
            .unwrap()
            .last()
            .unwrap()
            .clone();
        assert_eq!(last["role"], "tool");
        assert_eq!(last["content"], "Long run on Sunday");
    }

    /// One real run against the Ollama on this machine:
    /// `cargo test live_local -- --ignored --nocapture` (`HEARTH_LOCAL_MODEL` picks the model).
    #[test]
    #[ignore]
    fn live_local() {
        let root = temp_dir("live");
        fs::write(root.join("plan.md"), "Long run: Sunday, 18 km.").unwrap();
        let req = Request {
            model: std::env::var("HEARTH_LOCAL_MODEL").ok(),
            prompt: "How long is my long run? Check plan.md.".into(),
            history: vec![],
            cwd: root,
            allow_edits: false,
            personal_memory: None,
            space: None,
            images: vec![],
        };
        let events = std::sync::Mutex::new(vec![]);
        run(req, &AtomicBool::new(false), &|e: TaskEvent| {
            println!("{e:?}");
            events.lock().unwrap().push(e);
        });
        let events = events.into_inner().unwrap();
        assert!(
            matches!(events.last(), Some(TaskEvent::Done { .. })),
            "{events:?}"
        );
    }
}
