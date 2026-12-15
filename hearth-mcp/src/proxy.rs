//! What an agent runs: MCP over stdio on one side, the connector's remote
//! MCP server (Streamable HTTP) on the other, with Hearth's sign-in added.

use crate::oauth;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::{Arc, Mutex};
use std::thread;

#[derive(Clone)]
struct Shared {
    id: String,
    url: String,
    agent: ureq::Agent,
    session: Arc<Mutex<Option<String>>>,
    protocol: Arc<Mutex<Option<String>>>,
    out: Arc<Mutex<std::io::Stdout>>,
}

impl Shared {
    fn write(&self, msg: &Value) {
        let mut out = self.out.lock().unwrap();
        let _ = writeln!(out, "{msg}");
        let _ = out.flush();
    }

    fn write_error(&self, id: &Value, message: &str) {
        self.write(
            &json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32000, "message": message}}),
        );
    }

    fn post(&self, body: &str, token: &str) -> Result<ureq::http::Response<ureq::Body>, String> {
        let mut req = self
            .agent
            .post(&self.url)
            .header("Authorization", format!("Bearer {token}"))
            .header("Content-Type", "application/json")
            .header("Accept", "application/json, text/event-stream");
        if let Some(s) = self.session.lock().unwrap().clone() {
            req = req.header("Mcp-Session-Id", s);
        }
        if let Some(p) = self.protocol.lock().unwrap().clone() {
            req = req.header("MCP-Protocol-Version", p);
        }
        req.send(body)
            .map_err(|e| format!("Could not reach {}: {e}", self.url))
    }

    /// Sends one message from the agent and writes whatever comes back.
    fn forward(&self, msg: Value) {
        let id = msg.get("id").cloned();
        let is_request = id.is_some() && msg.get("method").is_some();
        let is_initialize = msg.get("method").and_then(Value::as_str) == Some("initialize");
        let body = msg.to_string();

        let fail = |m: &str| {
            if let (true, Some(id)) = (is_request, &id) {
                self.write_error(id, m);
            } else {
                eprintln!("hearth-mcp: {m}");
            }
        };

        let mut res = match oauth::access_token(&self.id, false).and_then(|t| self.post(&body, &t))
        {
            Ok(r) => r,
            Err(e) => return fail(&e),
        };
        if res.status().as_u16() == 401 {
            // The token was revoked or expired early: renew it once and retry.
            res = match oauth::access_token(&self.id, true).and_then(|t| self.post(&body, &t)) {
                Ok(r) => r,
                Err(e) => return fail(&e),
            };
        }

        let status = res.status().as_u16();
        if let Some(s) = res
            .headers()
            .get("mcp-session-id")
            .and_then(|v| v.to_str().ok())
        {
            *self.session.lock().unwrap() = Some(s.to_string());
        }
        if status == 202 || status == 204 {
            return;
        }
        if !(200..300).contains(&status) {
            let detail = res.body_mut().read_to_string().unwrap_or_default();
            let hint = if status == 401 || status == 403 {
                " Open Hearth › Connectors to sign in again."
            } else {
                ""
            };
            return fail(&format!(
                "{} answered {status}.{hint} {}",
                self.id,
                detail.chars().take(300).collect::<String>()
            ));
        }

        let is_sse = res
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|c| c.starts_with("text/event-stream"));
        let reader = res.into_body().into_reader();
        let messages: Box<dyn Iterator<Item = Value>> = if is_sse {
            Box::new(sse_messages(reader))
        } else {
            let mut text = String::new();
            let mut r = reader;
            let _ = r.read_to_string(&mut text);
            match serde_json::from_str::<Value>(&text) {
                Ok(Value::Array(items)) => Box::new(items.into_iter()),
                Ok(v) => Box::new(std::iter::once(v)),
                Err(_) => Box::new(std::iter::empty()),
            }
        };
        for m in messages {
            if is_initialize && let Some(v) = m["result"]["protocolVersion"].as_str() {
                *self.protocol.lock().unwrap() = Some(v.to_string());
            }
            self.write(&m);
        }
    }
}

/// Reads `data:` payloads from a server-sent event stream, one JSON message per event.
fn sse_messages(reader: impl Read + 'static) -> impl Iterator<Item = Value> {
    let mut lines = BufReader::new(reader).lines();
    let mut data = String::new();
    std::iter::from_fn(move || {
        loop {
            match lines.next() {
                Some(Ok(line)) => {
                    if line.is_empty() {
                        if !data.is_empty() {
                            let event = std::mem::take(&mut data);
                            if let Ok(v) = serde_json::from_str(&event) {
                                return Some(v);
                            }
                        }
                    } else if let Some(rest) = line.strip_prefix("data:") {
                        if !data.is_empty() {
                            data.push('\n');
                        }
                        data.push_str(rest.strip_prefix(' ').unwrap_or(rest));
                    }
                }
                _ => {
                    let event = std::mem::take(&mut data);
                    return serde_json::from_str(&event).ok();
                }
            }
        }
    })
}

pub fn serve(id: &str) -> Result<(), String> {
    let cred = crate::store::load(id)?;
    let shared = Shared {
        id: id.to_string(),
        url: cred
            .as_ref()
            .map(|c| c.server_url.clone())
            .unwrap_or_default(),
        agent: oauth::agent(),
        session: Arc::default(),
        protocol: Arc::default(),
        out: Arc::new(Mutex::new(std::io::stdout())),
    };
    let stdin = std::io::stdin();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let Ok(msg) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if cred.is_none() {
            if let (Some(id_v), Some(_)) = (msg.get("id"), msg.get("method")) {
                shared.write_error(
                    id_v,
                    &format!("Not signed in to {id}. Open Hearth › Connectors to sign in."),
                );
            }
            continue;
        }
        // initialize must finish first so later messages carry the session id;
        // everything after it runs in parallel, as tool calls can be slow.
        if msg.get("method").and_then(Value::as_str) == Some("initialize") {
            shared.forward(msg);
        } else {
            let s = shared.clone();
            thread::spawn(move || s.forward(msg));
        }
    }
    // The agent closed stdin: end the remote session politely.
    if let Some(session) = shared.session.lock().unwrap().clone()
        && let Ok(token) = oauth::access_token(id, false)
    {
        let _ = shared
            .agent
            .delete(&shared.url)
            .header("Authorization", format!("Bearer {token}"))
            .header("Mcp-Session-Id", session)
            .call();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sse_events() {
        let stream = "event: message\ndata: {\"id\":1}\n\n: comment\ndata: {\"id\":\ndata: 2}\n\n";
        let got: Vec<Value> =
            sse_messages(std::io::Cursor::new(stream.as_bytes().to_vec())).collect();
        assert_eq!(got, vec![json!({"id": 1}), json!({"id": 2})]);
    }
}
