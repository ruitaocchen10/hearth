//! Signing in to a remote MCP server the way the MCP spec describes:
//! discover the authorization server, register Hearth as a client, then a
//! browser sign-in with PKCE and a one-time callback on 127.0.0.1.

use crate::store::{self, Credential};
use base64::Engine;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant};
use url::Url;

const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(300);

pub fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .user_agent("Hearth/0.1")
        .build()
        .into()
}

struct Discovery {
    resource: Option<String>,
    scopes: Vec<String>,
    authorization_endpoint: String,
    token_endpoint: String,
    registration_endpoint: Option<String>,
}

fn get_json(agent: &ureq::Agent, url: &str) -> Option<Value> {
    let mut res = agent
        .get(url)
        .header("Accept", "application/json")
        .call()
        .ok()?;
    if res.status().as_u16() != 200 {
        return None;
    }
    res.body_mut().read_json::<Value>().ok()
}

/// `https://host/path` → the `.well-known` locations to try, path-specific first.
fn well_known(base: &Url, name: &str) -> Vec<String> {
    let origin = base.origin().ascii_serialization();
    let path = base.path().trim_end_matches('/');
    let mut out = Vec::new();
    if !path.is_empty() {
        out.push(format!("{origin}/.well-known/{name}{path}"));
        out.push(format!("{origin}{path}/.well-known/{name}"));
    }
    out.push(format!("{origin}/.well-known/{name}"));
    out
}

fn discover(agent: &ureq::Agent, server_url: &str) -> Result<Discovery, String> {
    let server = Url::parse(server_url).map_err(|e| format!("That isn't a valid address: {e}"))?;

    // An unauthenticated request should answer 401 and point at its metadata.
    let probe = agent
        .post(server_url)
        .header("Content-Type", "application/json")
        .header("Accept", "application/json, text/event-stream")
        .send(r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"Hearth","version":"0.1"}}}"#)
        .map_err(|e| format!("Could not reach {server_url}: {e}"))?;
    let header = probe
        .headers()
        .get("www-authenticate")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let hinted = header
        .split("resource_metadata=\"")
        .nth(1)
        .and_then(|s| s.split('"').next())
        .map(str::to_string);

    let mut candidates: Vec<String> = hinted.into_iter().collect();
    candidates.extend(well_known(&server, "oauth-protected-resource"));
    let prm = candidates.iter().find_map(|u| get_json(agent, u));

    let issuer = prm
        .as_ref()
        .and_then(|m| m["authorization_servers"][0].as_str().map(str::to_string))
        .unwrap_or_else(|| server.origin().ascii_serialization());
    let resource = prm
        .as_ref()
        .and_then(|m| m["resource"].as_str().map(str::to_string));
    let scopes = prm
        .as_ref()
        .and_then(|m| m["scopes_supported"].as_array())
        .map(|a| {
            a.iter()
                .filter_map(|s| s.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();

    let issuer_url =
        Url::parse(&issuer).map_err(|e| format!("Bad authorization server address: {e}"))?;
    let mut as_urls = well_known(&issuer_url, "oauth-authorization-server");
    as_urls.extend(well_known(&issuer_url, "openid-configuration"));
    let meta = as_urls
        .iter()
        .find_map(|u| get_json(agent, u))
        .ok_or("This server doesn't say how to sign in, so Hearth can't connect to it.")?;

    let field = |k: &str| meta[k].as_str().map(str::to_string);
    Ok(Discovery {
        resource,
        scopes,
        authorization_endpoint: field("authorization_endpoint")
            .ok_or("The sign-in page is missing from the server's details.")?,
        token_endpoint: field("token_endpoint")
            .ok_or("The token address is missing from the server's details.")?,
        registration_endpoint: field("registration_endpoint"),
    })
}

fn random_string(len: usize) -> String {
    const CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~";
    let mut bytes = vec![0u8; len];
    getrandom::fill(&mut bytes).expect("the system random source works");
    bytes
        .iter()
        .map(|b| CHARS[*b as usize % CHARS.len()] as char)
        .collect()
}

fn pkce_challenge(verifier: &str) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

fn register(
    agent: &ureq::Agent,
    endpoint: &str,
    redirect_uri: &str,
) -> Result<(String, Option<String>), String> {
    let mut res = agent
        .post(endpoint)
        .send_json(json!({
            "client_name": "Hearth",
            "redirect_uris": [redirect_uri],
            "grant_types": ["authorization_code", "refresh_token"],
            "response_types": ["code"],
            "token_endpoint_auth_method": "none",
        }))
        .map_err(|e| format!("Could not register Hearth with this server: {e}"))?;
    let status = res.status().as_u16();
    let body: Value = res.body_mut().read_json().unwrap_or(Value::Null);
    if !(200..300).contains(&status) {
        return Err(format!(
            "This server wouldn't register Hearth as an app ({status}): {}",
            error_text(&body)
        ));
    }
    let id = body["client_id"]
        .as_str()
        .ok_or("The server registered Hearth but sent no client id.")?
        .to_string();
    Ok((id, body["client_secret"].as_str().map(str::to_string)))
}

fn error_text(body: &Value) -> String {
    body["error_description"]
        .as_str()
        .or(body["error"].as_str())
        .map(str::to_string)
        .unwrap_or_else(|| body.to_string())
}

/// Waits for the browser to come back to 127.0.0.1 with the code.
fn wait_for_code(listener: TcpListener, state: &str) -> Result<String, String> {
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let started = Instant::now();
    loop {
        match listener.accept() {
            Ok((mut stream, _)) => {
                stream.set_nonblocking(false).ok();
                let mut line = String::new();
                BufReader::new(&stream).read_line(&mut line).ok();
                let target = line.split_whitespace().nth(1).unwrap_or("/");
                let url =
                    Url::parse(&format!("http://127.0.0.1{target}")).map_err(|e| e.to_string())?;
                if url.path() != "/callback" {
                    let _ =
                        stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n");
                    continue;
                }
                let q = |k: &str| {
                    url.query_pairs()
                        .find(|(key, _)| key == k)
                        .map(|(_, v)| v.into_owned())
                };
                let (ok, message) = match (q("code"), q("state"), q("error")) {
                    (Some(code), Some(s), _) if s == state => (
                        Ok(code),
                        "You're signed in. You can close this tab and go back to Hearth.",
                    ),
                    (_, _, Some(err)) => (
                        Err(format!(
                            "Sign-in was cancelled or refused: {}",
                            q("error_description").unwrap_or(err)
                        )),
                        "Sign-in didn't finish. You can close this tab.",
                    ),
                    _ => (
                        Err("The sign-in reply didn't match this request.".to_string()),
                        "Sign-in didn't finish. You can close this tab.",
                    ),
                };
                let html = format!(
                    "<!doctype html><meta charset=utf-8><title>Hearth</title><body style=\"font:16px -apple-system,sans-serif;color:#37352f;display:grid;place-items:center;height:90vh\"><p>{message}</p>"
                );
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}",
                    html.len()
                );
                return ok;
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if started.elapsed() > SIGN_IN_TIMEOUT {
                    return Err("Sign-in timed out after 5 minutes.".into());
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(e) => return Err(e.to_string()),
        }
    }
}

fn token_request(
    agent: &ureq::Agent,
    endpoint: &str,
    form: &[(&str, &str)],
) -> Result<Value, String> {
    let mut res = agent
        .post(endpoint)
        .header("Accept", "application/json")
        .send_form(form.iter().copied())
        .map_err(|e| format!("Could not reach the sign-in server: {e}"))?;
    let status = res.status().as_u16();
    let body: Value = res.body_mut().read_json().unwrap_or(Value::Null);
    if !(200..300).contains(&status) || body["access_token"].as_str().is_none() {
        return Err(format!(
            "The server refused the sign-in ({status}): {}",
            error_text(&body)
        ));
    }
    Ok(body)
}

fn expires_at(body: &Value) -> Option<u64> {
    body["expires_in"].as_u64().map(|s| store::now() + s)
}

/// Says whether Hearth can sign in to this server on its own, without signing in.
pub fn check(server_url: &str) -> Result<Value, String> {
    let d = discover(&agent(), server_url)?;
    Ok(json!({
        "ok": true,
        "canSignIn": d.registration_endpoint.is_some(),
        "reason": if d.registration_endpoint.is_some() { Value::Null } else {
            json!("This server only works with apps registered with it in advance.")
        },
    }))
}

pub fn login(id: &str, server_url: &str) -> Result<(), String> {
    let agent = agent();
    let d = discover(&agent, server_url)?;
    let listener = TcpListener::bind("127.0.0.1:0")
        .map_err(|e| format!("Could not open a local port for the sign-in: {e}"))?;
    let redirect_uri = format!(
        "http://127.0.0.1:{}/callback",
        listener.local_addr().map_err(|e| e.to_string())?.port()
    );

    let endpoint = d
        .registration_endpoint
        .as_deref()
        .ok_or("This server only works with apps registered with it in advance, so Hearth can't sign in to it yet.")?;
    let (client_id, client_secret) = register(&agent, endpoint, &redirect_uri)?;

    let verifier = random_string(64);
    let state = random_string(32);
    let mut auth = Url::parse(&d.authorization_endpoint).map_err(|e| e.to_string())?;
    {
        let mut q = auth.query_pairs_mut();
        q.append_pair("response_type", "code")
            .append_pair("client_id", &client_id)
            .append_pair("redirect_uri", &redirect_uri)
            .append_pair("code_challenge", &pkce_challenge(&verifier))
            .append_pair("code_challenge_method", "S256")
            .append_pair("state", &state);
        if let Some(r) = &d.resource {
            q.append_pair("resource", r);
        }
        if !d.scopes.is_empty() {
            q.append_pair("scope", &d.scopes.join(" "));
        }
    }
    eprintln!("Opening your browser to sign in…");
    std::process::Command::new("open")
        .arg(auth.as_str())
        .status()
        .map_err(|e| format!("Could not open the browser: {e}"))?;

    let code = wait_for_code(listener, &state)?;
    let mut form = vec![
        ("grant_type", "authorization_code"),
        ("code", code.as_str()),
        ("redirect_uri", redirect_uri.as_str()),
        ("client_id", client_id.as_str()),
        ("code_verifier", verifier.as_str()),
    ];
    if let Some(r) = &d.resource {
        form.push(("resource", r));
    }
    if let Some(s) = &client_secret {
        form.push(("client_secret", s));
    }
    let body = token_request(&agent, &d.token_endpoint, &form)?;

    store::save(
        id,
        &Credential {
            server_url: server_url.to_string(),
            resource: d.resource,
            token_endpoint: d.token_endpoint,
            client_id,
            client_secret,
            access_token: body["access_token"]
                .as_str()
                .unwrap_or_default()
                .to_string(),
            refresh_token: body["refresh_token"].as_str().map(str::to_string),
            expires_at: expires_at(&body),
        },
    )
}

/// Returns a usable access token, refreshing it first if it has expired or
/// `force` is set (after the server answered 401).
pub fn access_token(id: &str, force: bool) -> Result<String, String> {
    let _guard = store::lock(id)?;
    // Read inside the lock: another agent may have just refreshed it.
    let mut cred = store::load(id)?
        .ok_or_else(|| format!("Not signed in to {id}. Open Hearth › Connectors to sign in."))?;
    if !force && !cred.expires_soon() {
        return Ok(cred.access_token);
    }
    let Some(refresh) = cred.refresh_token.clone() else {
        return Err(format!(
            "Your {id} sign-in has expired. Open Hearth › Connectors to sign in again."
        ));
    };
    let mut form = vec![
        ("grant_type", "refresh_token"),
        ("refresh_token", refresh.as_str()),
        ("client_id", cred.client_id.as_str()),
    ];
    if let Some(r) = &cred.resource {
        form.push(("resource", r));
    }
    if let Some(s) = &cred.client_secret {
        form.push(("client_secret", s));
    }
    let body = token_request(&agent(), &cred.token_endpoint, &form)
        .map_err(|e| format!("Your {id} sign-in couldn't be renewed ({e}). Open Hearth › Connectors to sign in again."))?;
    cred.access_token = body["access_token"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    if let Some(r) = body["refresh_token"].as_str() {
        cred.refresh_token = Some(r.to_string());
    }
    cred.expires_at = expires_at(&body);
    store::save(id, &cred)?;
    Ok(cred.access_token)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_matches_rfc_7636_example() {
        assert_eq!(
            pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn well_known_tries_path_first() {
        let u = Url::parse("https://mcp.example.com/v1/mcp").unwrap();
        assert_eq!(
            well_known(&u, "oauth-protected-resource"),
            vec![
                "https://mcp.example.com/.well-known/oauth-protected-resource/v1/mcp",
                "https://mcp.example.com/v1/mcp/.well-known/oauth-protected-resource",
                "https://mcp.example.com/.well-known/oauth-protected-resource",
            ]
        );
        let root = Url::parse("https://mcp.example.com").unwrap();
        assert_eq!(
            well_known(&root, "x"),
            vec!["https://mcp.example.com/.well-known/x"]
        );
    }

    #[test]
    fn random_strings_are_pkce_safe() {
        let s = random_string(64);
        assert_eq!(s.len(), 64);
        assert!(
            s.chars()
                .all(|c| c.is_ascii_alphanumeric() || "-._~".contains(c))
        );
    }
}
