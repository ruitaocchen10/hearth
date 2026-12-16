//! Runs a task through an agent's own CLI, so it uses the user's own sign-in
//! (Claude subscription, ChatGPT sign-in) rather than an API key.
//!
//! Each CLI's streamed output is turned into the same few `TaskEvent`s, which
//! the UI renders without knowing which agent produced them.

use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "event",
    content = "data"
)]
pub enum TaskEvent {
    /// The agent's session id, to continue the conversation on the next turn.
    Session {
        id: String,
    },
    /// The exact model the agent is running, as it reports it, e.g. claude-sonnet-5-5.
    Model {
        id: String,
    },
    /// A piece of the answer, to append.
    Text {
        delta: String,
    },
    /// A whole message, for agents that don't stream text in pieces.
    Message {
        text: String,
    },
    /// Something the agent did: a tool, a command, a file change.
    Tool {
        label: String,
    },
    /// How much of the plan's usage limit is used.
    Usage {
        label: String,
    },
    Done {
        cost_usd: Option<f64>,
    },
    /// kind: "limit", "auth", "not_installed", "stopped" or "failed"
    Failed {
        kind: String,
        message: String,
    },
}

/// Puts an error message into one of the kinds the UI handles differently.
pub fn classify(message: &str) -> &'static str {
    let m = message.to_lowercase();
    let limit = [
        "usage limit",
        "rate limit",
        "hit your limit",
        "limit reached",
        "quota",
        "out of credits",
        "too many requests",
    ];
    let auth = [
        "not logged in",
        "log in",
        "login",
        "sign in",
        "unauthorized",
        "authentication",
        "invalid api key",
        "401",
    ];
    if limit.iter().any(|w| m.contains(w)) {
        "limit"
    } else if auth.iter().any(|w| m.contains(w)) {
        "auth"
    } else {
        "failed"
    }
}

fn failed(message: impl Into<String>) -> TaskEvent {
    let message = message.into();
    TaskEvent::Failed {
        kind: classify(&message).into(),
        message,
    }
}

/// Turns MCP tool names like `mcp__github__get_file` into `github · get_file`.
fn tool_label(name: &str) -> String {
    match name
        .strip_prefix("mcp__")
        .and_then(|rest| rest.split_once("__"))
    {
        Some((server, tool)) => format!(
            "{} · {}",
            server.replace("claude_ai_", "").replace('_', " "),
            tool
        ),
        None => name.to_string(),
    }
}

fn str_at<'a>(v: &'a Value, path: &[&str]) -> Option<&'a str> {
    path.iter()
        .try_fold(v, |v, k| v.get(*k))
        .and_then(Value::as_str)
}

/// Parses `claude -p --output-format stream-json --verbose --include-partial-messages`.
pub fn parse_claude(line: &str) -> Vec<TaskEvent> {
    let Ok(v) = serde_json::from_str::<Value>(line) else {
        return vec![];
    };
    match v.get("type").and_then(Value::as_str) {
        Some("system") if str_at(&v, &["subtype"]) == Some("init") => {
            let session = str_at(&v, &["session_id"]).map(|id| TaskEvent::Session { id: id.into() });
            let model = str_at(&v, &["model"]).map(|id| TaskEvent::Model { id: id.into() });
            session.into_iter().chain(model).collect()
        }
        Some("stream_event") => {
            let delta = &v["event"]["delta"];
            if str_at(&v, &["event", "type"]) == Some("content_block_delta")
                && str_at(delta, &["type"]) == Some("text_delta")
                && let Some(text) = str_at(delta, &["text"])
            {
                return vec![TaskEvent::Text { delta: text.into() }];
            }
            vec![]
        }
        // Text already arrived in pieces; whole messages only add the tools used.
        Some("assistant") => v["message"]["content"]
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .filter(|i| str_at(i, &["type"]) == Some("tool_use"))
                    .filter_map(|i| str_at(i, &["name"]))
                    .map(|n| TaskEvent::Tool {
                        label: tool_label(n),
                    })
                    .collect()
            })
            .unwrap_or_default(),
        Some("rate_limit_event") => {
            let info = &v["rate_limit_info"];
            if let Some(status) =
                str_at(info, &["status"]).filter(|s| *s != "allowed" && *s != "allowed_warning")
            {
                return vec![TaskEvent::Failed {
                    kind: "limit".into(),
                    message: format!("Your Claude plan's usage limit was reached ({status})."),
                }];
            }
            // Report the window closest to its limit.
            let worst = info["unifiedWindows"].as_object().and_then(|w| {
                w.iter()
                    .filter_map(|(name, win)| {
                        win["utilization"].as_f64().map(|u| (name.clone(), u))
                    })
                    .max_by(|a, b| a.1.total_cmp(&b.1))
            });
            worst
                .map(|(name, u)| {
                    let window = name
                        .replace("five_hour", "5-hour")
                        .replace("seven_day", "weekly")
                        .replace('_', " ");
                    vec![TaskEvent::Usage {
                        label: format!("{:.0}% of your {window} Claude limit used", u * 100.0),
                    }]
                })
                .unwrap_or_default()
        }
        Some("result") => {
            if v["is_error"].as_bool() == Some(true) {
                let msg = str_at(&v, &["result"])
                    .or(str_at(&v, &["subtype"]))
                    .unwrap_or("Claude Code stopped with an error");
                vec![failed(msg)]
            } else {
                vec![TaskEvent::Done {
                    cost_usd: v["total_cost_usd"].as_f64(),
                }]
            }
        }
        _ => vec![],
    }
}

/// Parses `codex exec --json`.
pub fn parse_codex(line: &str) -> Vec<TaskEvent> {
    let Ok(v) = serde_json::from_str::<Value>(line) else {
        return vec![];
    };
    let item = &v["item"];
    match v.get("type").and_then(Value::as_str) {
        Some("thread.started") => str_at(&v, &["thread_id"])
            .map(|id| vec![TaskEvent::Session { id: id.into() }])
            .unwrap_or_default(),
        Some("item.started") => match str_at(item, &["type"]) {
            Some("command_execution") => {
                vec![TaskEvent::Tool {
                    label: format!("Ran {}", str_at(item, &["command"]).unwrap_or("a command")),
                }]
            }
            Some("mcp_tool_call") => vec![TaskEvent::Tool {
                label: format!(
                    "{} · {}",
                    str_at(item, &["server"]).unwrap_or("connector"),
                    str_at(item, &["tool"]).unwrap_or("tool")
                ),
            }],
            Some("web_search") => vec![TaskEvent::Tool {
                label: "Searched the web".into(),
            }],
            _ => vec![],
        },
        Some("item.completed") => match str_at(item, &["type"]) {
            Some("agent_message") => str_at(item, &["text"])
                .map(|t| vec![TaskEvent::Message { text: t.into() }])
                .unwrap_or_default(),
            Some("file_change") => vec![TaskEvent::Tool {
                label: "Changed files".into(),
            }],
            _ => vec![],
        },
        Some("turn.completed") => vec![TaskEvent::Done { cost_usd: None }],
        Some("turn.failed") => vec![failed(
            str_at(&v, &["error", "message"]).unwrap_or("Codex stopped with an error"),
        )],
        Some("error") => vec![failed(
            str_at(&v, &["message"]).unwrap_or("Codex stopped with an error"),
        )],
        _ => vec![],
    }
}

/// Turns Gemini CLI tool names into words; anything else shows as named.
fn gemini_tool_label(name: &str, params: &Value) -> String {
    let arg = |k: &str| params.get(k).and_then(Value::as_str);
    match name {
        "run_shell_command" => format!("Ran {}", arg("command").unwrap_or("a command")),
        "read_file" | "read_many_files" => "Read files".into(),
        "write_file" | "replace" => "Changed files".into(),
        "google_web_search" => "Searched the web".into(),
        "web_fetch" => "Read a web page".into(),
        "glob" | "search_file_content" | "grep" | "list_directory" => "Looked through files".into(),
        other => tool_label(other).replace("__", " · "),
    }
}

/// Parses `gemini --output-format stream-json`.
pub fn parse_gemini(line: &str) -> Vec<TaskEvent> {
    let Ok(v) = serde_json::from_str::<Value>(line) else {
        return vec![];
    };
    match v.get("type").and_then(Value::as_str) {
        Some("init") => {
            let session = str_at(&v, &["session_id"]).map(|id| TaskEvent::Session { id: id.into() });
            // "auto" names no model; Gemini CLI picks one per request.
            let model = str_at(&v, &["model"])
                .filter(|m| *m != "auto")
                .map(|id| TaskEvent::Model { id: id.into() });
            session.into_iter().chain(model).collect()
        }
        Some("message") if str_at(&v, &["role"]) == Some("assistant") => {
            let Some(text) = str_at(&v, &["content"]) else {
                return vec![];
            };
            if v["delta"].as_bool() == Some(true) {
                vec![TaskEvent::Text { delta: text.into() }]
            } else {
                vec![TaskEvent::Message { text: text.into() }]
            }
        }
        Some("tool_use") => vec![TaskEvent::Tool {
            label: gemini_tool_label(
                str_at(&v, &["tool_name"]).unwrap_or("tool"),
                &v["parameters"],
            ),
        }],
        Some("result") => {
            if str_at(&v, &["status"]) == Some("error") {
                vec![failed(
                    str_at(&v, &["error", "message"]).unwrap_or("Gemini CLI stopped with an error"),
                )]
            } else {
                vec![TaskEvent::Done { cost_usd: None }]
            }
        }
        // Warnings don't stop the run; errors end it with a result too.
        _ => vec![],
    }
}

/// Gemini CLI asks before it uses an MCP server's tools, which a background run
/// can't answer, so each run gets a policy that allows the connectors chosen for it.
fn gemini_policy(connectors: &[String]) -> String {
    let mut text =
        String::from("# Written by Hearth for its tasks: these connectors run without asking.\n");
    for c in connectors {
        text.push_str(&format!(
            "\n[[rule]]\nmcpName = \"{c}\"\ndecision = \"allow\"\npriority = 100\n"
        ));
    }
    text
}

/// Muse Code's output format isn't documented yet, so its lines are shown as text.
pub fn parse_plain(line: &str) -> Vec<TaskEvent> {
    vec![TaskEvent::Text {
        delta: format!("{line}\n"),
    }]
}

pub struct Invocation {
    pub args: Vec<String>,
    pub parse: fn(&str) -> Vec<TaskEvent>,
    /// Environment variables to set for the agent.
    pub env: Vec<(String, String)>,
    /// Files to write before the agent starts, such as a policy it reads.
    pub files: Vec<(std::path::PathBuf, String)>,
}

/// The command line for each agent. The prompt always goes in on stdin, so
/// nothing in it can be read as a flag.
/// `connectors` are the Hearth connector entries (`hearth-<id>`) switched on for
/// this agent. Claude Code refuses MCP tools in a background run unless they're
/// allowed by name; the user already chose these, so they're allowed.
pub fn invocation(
    agent: &str,
    allow_edits: bool,
    resume: Option<&str>,
    connectors: &[String],
    model: Option<&str>,
    effort: Option<&str>,
) -> Option<Invocation> {
    let s = |x: &str| x.to_string();
    match agent {
        "claude" => {
            let mut args = vec![
                s("-p"),
                s("--output-format"),
                s("stream-json"),
                s("--verbose"),
                s("--include-partial-messages"),
            ];
            // "default" lets it read and answer; anything that needs approval is refused,
            // since a background run has nobody to ask.
            args.extend([
                s("--permission-mode"),
                s(if allow_edits {
                    "acceptEdits"
                } else {
                    "default"
                }),
            ]);
            if !connectors.is_empty() {
                args.push(s("--allowedTools"));
                args.extend(connectors.iter().map(|c| format!("mcp__{c}")));
            }
            if let Some(m) = model {
                args.extend([s("--model"), s(m)]);
            }
            if let Some(e) = effort {
                args.extend([s("--effort"), s(e)]);
            }
            if let Some(id) = resume {
                args.extend([s("--resume"), s(id)]);
            }
            Some(Invocation {
                args,
                parse: parse_claude,
                env: vec![],
                files: vec![],
            })
        }
        "codex" => {
            let mut args = vec![
                s("exec"),
                s("--json"),
                s("--skip-git-repo-check"),
                s("-s"),
                s(if allow_edits {
                    "workspace-write"
                } else {
                    "read-only"
                }),
            ];
            if let Some(m) = model {
                args.extend([s("-m"), s(m)]);
            }
            if let Some(e) = effort {
                args.extend([s("-c"), format!("model_reasoning_effort={e}")]);
            }
            // Options go before `resume`, which takes only the session and prompt.
            if let Some(id) = resume {
                args.extend([s("resume"), s(id)]);
            }
            args.push(s("-"));
            Some(Invocation {
                args,
                parse: parse_codex,
                env: vec![],
                files: vec![],
            })
        }
        "gemini" => {
            // Without -p, Gemini CLI reads the prompt from stdin when it isn't a terminal.
            let mut args = vec![
                s("--output-format"),
                s("stream-json"),
                // "default" lets it read and answer; tools that need approval are
                // refused, since a background run has nobody to ask.
                s("--approval-mode"),
                s(if allow_edits { "auto_edit" } else { "default" }),
            ];
            let mut files = vec![];
            if !connectors.is_empty() {
                let mut sorted = connectors.to_vec();
                sorted.sort();
                let path = crate::memory::hearth_home()
                    .join("policies")
                    .join(format!("gemini-{}.toml", sorted.join("+")));
                args.extend([s("--policy"), path.display().to_string()]);
                files.push((path, gemini_policy(&sorted)));
            }
            if let Some(m) = model {
                args.extend([s("--model"), s(m)]);
            }
            if let Some(id) = resume {
                args.extend([s("--resume"), s(id)]);
            }
            Some(Invocation {
                args,
                parse: parse_gemini,
                // Headless runs stop in folders Gemini CLI hasn't been told to trust.
                // Tasks run only in folders the user picked, so trust it for this run.
                env: vec![(s("GEMINI_CLI_TRUST_WORKSPACE"), s("true"))],
                files,
            })
        }
        "muse" => Some(Invocation {
            args: vec![s("exec"), s("-")],
            parse: parse_plain,
            env: vec![],
            files: vec![],
        }),
        _ => None,
    }
}

/// Lets the agent see the files attached to this turn. Codex takes images
/// with `-i`; Claude Code and Gemini CLI get the attachments folder opened to
/// them and find the paths in the prompt (see `media::prompt_note`).
pub fn attach(agent: &str, inv: &mut Invocation, files: &[(std::path::PathBuf, crate::media::Kind)]) {
    let Some(dir) = files.first().and_then(|(p, _)| p.parent()) else {
        return;
    };
    let dir = dir.display().to_string();
    match agent {
        "claude" => inv.args.extend(["--add-dir".to_string(), dir]),
        "gemini" => inv.args.extend(["--include-directories".to_string(), dir]),
        "codex" => {
            let images: Vec<String> = files
                .iter()
                .filter(|(_, k)| *k == crate::media::Kind::Image)
                .flat_map(|(p, _)| ["-i".to_string(), p.display().to_string()])
                .collect();
            if images.is_empty() {
                return;
            }
            // `-i` takes several files, so `--` ends the list before the
            // session id and the `-` that reads the prompt from stdin.
            let at = match inv.args.iter().position(|a| a == "resume") {
                Some(i) => i + 1,
                None => inv.args.len() - 1,
            };
            let mut insert = images;
            insert.push("--".to_string());
            inv.args.splice(at..at, insert);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_stream() {
        assert_eq!(
            parse_claude(r#"{"type":"system","subtype":"init","session_id":"s1"}"#),
            vec![TaskEvent::Session { id: "s1".into() }]
        );
        assert_eq!(
            parse_claude(r#"{"type":"system","subtype":"init","session_id":"s1","model":"claude-sonnet-5-5"}"#),
            vec![
                TaskEvent::Session { id: "s1".into() },
                TaskEvent::Model { id: "claude-sonnet-5-5".into() }
            ]
        );
        assert_eq!(
            parse_claude(
                r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"Hi"}}}"#
            ),
            vec![TaskEvent::Text { delta: "Hi".into() }]
        );
        assert_eq!(
            parse_claude(
                r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Hi"},{"type":"tool_use","name":"mcp__claude_ai_Gmail__search_threads"}]}}"#
            ),
            vec![TaskEvent::Tool {
                label: "Gmail · search_threads".into()
            }]
        );
        assert_eq!(
            parse_claude(
                r#"{"type":"result","is_error":false,"result":"Hi","total_cost_usd":0.5}"#
            ),
            vec![TaskEvent::Done {
                cost_usd: Some(0.5)
            }]
        );
        assert!(parse_claude("not json").is_empty());
    }

    #[test]
    fn claude_usage_and_limits() {
        let ok = r#"{"type":"rate_limit_event","rate_limit_info":{"status":"allowed","unifiedWindows":{"five_hour":{"utilization":0.29},"seven_day":{"utilization":0.35}}}}"#;
        assert_eq!(
            parse_claude(ok),
            vec![TaskEvent::Usage {
                label: "35% of your weekly Claude limit used".into()
            }]
        );
        let hit = r#"{"type":"rate_limit_event","rate_limit_info":{"status":"rejected"}}"#;
        assert!(matches!(&parse_claude(hit)[0], TaskEvent::Failed { kind, .. } if kind == "limit"));
    }

    #[test]
    fn codex_stream() {
        assert_eq!(
            parse_codex(r#"{"type":"thread.started","thread_id":"t1"}"#),
            vec![TaskEvent::Session { id: "t1".into() }]
        );
        assert_eq!(
            parse_codex(
                r#"{"type":"item.completed","item":{"id":"i","type":"agent_message","text":"Done."}}"#
            ),
            vec![TaskEvent::Message {
                text: "Done.".into()
            }]
        );
        assert_eq!(
            parse_codex(
                r#"{"type":"item.started","item":{"type":"command_execution","command":"ls"}}"#
            ),
            vec![TaskEvent::Tool {
                label: "Ran ls".into()
            }]
        );
        let limit = r#"{"type":"turn.failed","error":{"message":"You've hit your usage limit. Try again at 1:18 PM."}}"#;
        assert!(
            matches!(&parse_codex(limit)[0], TaskEvent::Failed { kind, .. } if kind == "limit")
        );
    }

    #[test]
    fn claude_may_use_hearth_connectors() {
        let args = invocation(
            "claude",
            false,
            None,
            &["hearth-atlassian".into()],
            None,
            None,
        )
        .unwrap()
        .args;
        let i = args.iter().position(|a| a == "--allowedTools").unwrap();
        assert_eq!(args[i + 1], "mcp__hearth-atlassian");
    }

    #[test]
    fn passes_model_and_effort() {
        let claude = invocation("claude", false, None, &[], Some("fable"), Some("max"))
            .unwrap()
            .args
            .join(" ");
        assert!(claude.contains("--model fable") && claude.contains("--effort max"));
        let codex = invocation(
            "codex",
            false,
            Some("t1"),
            &[],
            Some("gpt-6.2-sol"),
            Some("high"),
        )
        .unwrap()
        .args;
        let joined = codex.join(" ");
        assert!(
            joined.contains("-m gpt-6.2-sol") && joined.contains("-c model_reasoning_effort=high")
        );
        assert!(
            codex.iter().position(|a| a == "-m").unwrap()
                < codex.iter().position(|a| a == "resume").unwrap()
        );
        assert_eq!(&codex[codex.len() - 3..], &["resume", "t1", "-"]);
    }

    #[test]
    fn gemini_stream() {
        assert_eq!(
            parse_gemini(r#"{"type":"init","session_id":"g1","model":"auto"}"#),
            vec![TaskEvent::Session { id: "g1".into() }]
        );
        assert_eq!(
            parse_gemini(r#"{"type":"init","session_id":"g1","model":"gemini-3-pro"}"#),
            vec![
                TaskEvent::Session { id: "g1".into() },
                TaskEvent::Model { id: "gemini-3-pro".into() }
            ]
        );
        assert_eq!(
            parse_gemini(r#"{"type":"message","role":"assistant","content":"Hi","delta":true}"#),
            vec![TaskEvent::Text { delta: "Hi".into() }]
        );
        assert!(parse_gemini(r#"{"type":"message","role":"user","content":"secret"}"#).is_empty());
        assert_eq!(
            parse_gemini(
                r#"{"type":"tool_use","tool_name":"run_shell_command","tool_id":"t","parameters":{"command":"ls"}}"#
            ),
            vec![TaskEvent::Tool {
                label: "Ran ls".into()
            }]
        );
        assert_eq!(
            parse_gemini(r#"{"type":"result","status":"success","stats":{}}"#),
            vec![TaskEvent::Done { cost_usd: None }]
        );
        let quota = r#"{"type":"result","status":"error","error":{"type":"api","message":"Quota exceeded for this model"}}"#;
        assert!(
            matches!(&parse_gemini(quota)[0], TaskEvent::Failed { kind, .. } if kind == "limit")
        );
        assert!(
            parse_gemini(r#"{"type":"error","severity":"warning","message":"slow"}"#).is_empty()
        );
    }

    #[test]
    fn gemini_invocation() {
        let read_only = invocation("gemini", false, None, &[], None, None).unwrap();
        let joined = read_only.args.join(" ");
        assert!(joined.contains("--output-format stream-json"));
        assert!(joined.contains("--approval-mode default"));
        assert!(!joined.contains("--policy"));
        assert!(read_only.files.is_empty());
        assert!(
            read_only
                .env
                .contains(&("GEMINI_CLI_TRUST_WORKSPACE".into(), "true".into()))
        );

        let inv = invocation(
            "gemini",
            true,
            Some("g1"),
            &["hearth-vercel".into(), "hearth-atlassian".into()],
            Some("pro"),
            Some("high"),
        )
        .unwrap();
        let joined = inv.args.join(" ");
        assert!(joined.contains("--approval-mode auto_edit"));
        assert!(joined.contains("--model pro") && joined.contains("--resume g1"));
        assert!(!joined.contains("high"), "Gemini CLI takes no effort flag");
        let (path, policy) = &inv.files[0];
        assert!(path.ends_with("policies/gemini-hearth-atlassian+hearth-vercel.toml"));
        assert!(joined.contains(&path.display().to_string()));
        assert!(policy.contains("mcpName = \"hearth-atlassian\"\ndecision = \"allow\""));
        assert!(policy.contains("mcpName = \"hearth-vercel\""));
    }

    #[test]
    fn classifies_errors() {
        assert_eq!(classify("You've hit your usage limit"), "limit");
        assert_eq!(classify("Please run /login to sign in"), "auth");
        assert_eq!(classify("something broke"), "failed");
    }

    #[test]
    fn prompt_never_goes_on_the_command_line() {
        for agent in ["claude", "codex", "gemini", "muse"] {
            let inv = invocation(agent, false, Some("abc"), &[], None, None).unwrap();
            assert!(!inv.args.iter().any(|a| a.contains("secret prompt")));
        }
        let codex = invocation("codex", false, Some("abc"), &[], None, None)
            .unwrap()
            .args;
        assert_eq!(codex[0], "exec");
        assert_eq!(&codex[codex.len() - 3..], &["resume", "abc", "-"]);
        assert_eq!(codex.last().unwrap(), "-");
    }

    #[test]
    fn attachments() {
        use crate::media::Kind;
        use std::path::PathBuf;
        let files = vec![
            (PathBuf::from("/h/attachments/a.png"), Kind::Image),
            (PathBuf::from("/h/attachments/b.mp4"), Kind::Video),
        ];
        let mut codex = invocation("codex", false, None, &[], None, None).unwrap();
        attach("codex", &mut codex, &files);
        let tail: Vec<&str> = codex.args.iter().rev().take(4).rev().map(String::as_str).collect();
        assert_eq!(tail, ["-i", "/h/attachments/a.png", "--", "-"]);
        let mut resumed = invocation("codex", false, Some("abc"), &[], None, None).unwrap();
        attach("codex", &mut resumed, &files);
        let tail: Vec<&str> = resumed.args.iter().rev().take(6).rev().map(String::as_str).collect();
        assert_eq!(tail, ["resume", "-i", "/h/attachments/a.png", "--", "abc", "-"]);
        let mut claude = invocation("claude", false, None, &[], None, None).unwrap();
        attach("claude", &mut claude, &files);
        assert!(claude.args.join(" ").ends_with("--add-dir /h/attachments"));
        let mut none = invocation("claude", false, None, &[], None, None).unwrap();
        let before = none.args.clone();
        attach("claude", &mut none, &[]);
        assert_eq!(none.args, before);
    }
}
