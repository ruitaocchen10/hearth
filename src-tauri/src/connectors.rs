//! Connectors: signed in once through `hearth-mcp`, then switched on per agent.
//!
//! Each agent gets one entry per connector, `hearth-<id>`, which runs
//! `~/Hearth/bin/hearth-mcp serve <id>`. Tokens never appear in an agent's
//! config: hearth-mcp reads them from the Keychain when the agent starts it.
//!
//! Apps that aren't agent CLIs (Cursor, Claude Desktop, Windsurf, VS Code) get
//! the same entries in their MCP config files, through `apps`.

use crate::memory::{hearth_home, write_atomic};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Connector {
    pub id: String,
    pub name: String,
    pub url: String,
    /// Agent or app id ("claude", "codex", "cursor") → switched on.
    #[serde(default)]
    pub agents: BTreeMap<String, bool>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Registry {
    connectors: Vec<Connector>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectorView {
    #[serde(flatten)]
    pub connector: Connector,
    pub signed_in: bool,
    pub error: Option<String>,
}

fn registry_path() -> PathBuf {
    hearth_home().join("connectors.json")
}

/// Addresses a service has retired, and where it moved. A connector on an old
/// address is moved on load; its sign-in was for the old address, so it asks
/// for a new one.
const MOVED: &[(&str, &str)] = &[
    (
        "https://mcp.atlassian.com/v1/mcp",
        "https://mcp.atlassian.com/v2/mcp",
    ),
    (
        "https://mcp.atlassian.com/v1/sse",
        "https://mcp.atlassian.com/v2/mcp",
    ),
    ("https://mcp.linear.app/sse", "https://mcp.linear.app/mcp"),
];

fn current_url(url: &str) -> &str {
    MOVED
        .iter()
        .find(|(old, _)| *old == url)
        .map(|(_, new)| *new)
        .unwrap_or(url)
}

fn load() -> Result<Registry, String> {
    match fs::read_to_string(registry_path()) {
        Ok(text) => {
            let mut reg: Registry = serde_json::from_str(&text)
                .map_err(|e| format!("connectors.json is unreadable: {e}"))?;
            let mut changed = false;
            for c in &mut reg.connectors {
                let new = current_url(&c.url);
                if new != c.url {
                    c.url = new.to_string();
                    changed = true;
                }
            }
            if changed {
                save(&reg)?;
            }
            Ok(reg)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Registry::default()),
        Err(e) => Err(format!("Could not read connectors.json: {e}")),
    }
}

fn save(reg: &Registry) -> Result<(), String> {
    let text = serde_json::to_string_pretty(reg).map_err(|e| e.to_string())?;
    write_atomic(&registry_path(), &text)
        .map_err(|e| format!("Could not save connectors.json: {e}"))
}

/// Where agents run hearth-mcp from. A fixed path, so agent configs stay valid
/// when Hearth itself moves or updates.
pub fn installed_bin() -> PathBuf {
    hearth_home().join("bin").join("hearth-mcp")
}

/// The hearth-mcp that ships with this build of Hearth.
fn bundled_bin() -> PathBuf {
    if let Some(p) = std::env::var_os("HEARTH_MCP_BIN") {
        return PathBuf::from(p);
    }
    // Next to the app's own executable once bundled, else the dev build.
    if let Some(p) = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.join("hearth-mcp")))
        .filter(|p| p.exists())
    {
        return p;
    }
    PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../hearth-mcp/target/release/hearth-mcp"
    ))
}

/// Copies hearth-mcp into ~/Hearth/bin when it's missing or out of date.
pub fn install() -> Result<PathBuf, String> {
    let src = bundled_bin();
    let dest = installed_bin();
    let new = match fs::read(&src) {
        Ok(bytes) => bytes,
        // No build to copy from: keep using the copy already installed, if there is one.
        Err(_) if dest.is_file() => return Ok(dest),
        Err(_) => {
            return Err(format!(
                "hearth-mcp isn't built. Run `cargo build --release` in hearth-mcp/ (looked in {}).",
                src.display()
            ));
        }
    };
    if fs::read(&dest).ok().as_deref() != Some(new.as_slice()) {
        fs::create_dir_all(dest.parent().unwrap()).map_err(|e| e.to_string())?;
        // Write beside it and rename, so an agent running the old copy isn't disturbed.
        let tmp = dest.with_extension("new");
        fs::write(&tmp, &new).map_err(|e| e.to_string())?;
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
        fs::rename(&tmp, &dest).map_err(|e| e.to_string())?;
    }
    Ok(dest)
}

/// Runs hearth-mcp and reads the one JSON line it prints.
fn hearth_mcp(args: &[&str]) -> Result<Value, String> {
    let bin = install()?;
    let out = Command::new(&bin)
        .args(args)
        .output()
        .map_err(|e| format!("Could not run hearth-mcp: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout);
    let v: Value = text
        .lines()
        .rev()
        .find_map(|l| serde_json::from_str(l).ok())
        .ok_or_else(|| {
            format!(
                "hearth-mcp said: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            )
        })?;
    if v["ok"].as_bool() == Some(true) {
        Ok(v)
    } else {
        Err(v["error"]
            .as_str()
            .unwrap_or("hearth-mcp failed")
            .to_string())
    }
}

pub fn list() -> Result<Vec<ConnectorView>, String> {
    Ok(load()?
        .connectors
        .into_iter()
        .map(|c| {
            let status = hearth_mcp(&["status", &c.id]);
            // A sign-in for a different address (one that has since moved) doesn't count.
            let signed_in = status
                .as_ref()
                .map(|v| {
                    v["signedIn"].as_bool() == Some(true)
                        && v["server"].as_str() == Some(c.url.as_str())
                })
                .unwrap_or(false);
            ConnectorView {
                signed_in,
                error: status.err(),
                connector: c,
            }
        })
        .collect())
}

fn slug(name: &str) -> String {
    let s: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    if s.is_empty() {
        "connector".into()
    } else {
        s.chars().take(32).collect()
    }
}

/// Adds a connector after checking Hearth can sign in to it.
pub fn add(name: &str, url: &str) -> Result<Connector, String> {
    let url = url.trim();
    if !url.starts_with("https://") {
        return Err("Use the connector's https:// address.".into());
    }
    let check = hearth_mcp(&["check", url])?;
    if check["canSignIn"].as_bool() != Some(true) {
        return Err(check["reason"]
            .as_str()
            .unwrap_or("Hearth can't sign in to this server yet.")
            .to_string());
    }
    let mut reg = load()?;
    if let Some(existing) = reg.connectors.iter().find(|c| c.url == url) {
        return Ok(existing.clone());
    }
    let base = slug(name);
    let mut id = base.clone();
    let mut n = 2;
    while reg.connectors.iter().any(|c| c.id == id) {
        id = format!("{base}-{n}");
        n += 1;
    }
    let c = Connector {
        id,
        name: name.trim().to_string(),
        url: url.to_string(),
        agents: BTreeMap::new(),
    };
    reg.connectors.push(c.clone());
    save(&reg)?;
    Ok(c)
}

/// The `hearth-<id>` entries switched on for one agent.
/// Every connector set up in Hearth, as (id, name).
pub fn names() -> Vec<(String, String)> {
    load()
        .map(|r| r.connectors.into_iter().map(|c| (c.id, c.name)).collect())
        .unwrap_or_default()
}

pub fn entries_for(agent: &str) -> Vec<String> {
    load()
        .map(|r| {
            r.connectors
                .iter()
                .filter(|c| c.agents.get(agent) == Some(&true))
                .map(|c| entry_name(&c.id))
                .collect()
        })
        .unwrap_or_default()
}

/// The entries switched on for `agent` that a space also allows.
pub fn entries_for_space(agent: &str, allowed: &[String]) -> Vec<String> {
    let allowed: Vec<String> = allowed.iter().map(|id| entry_name(id)).collect();
    entries_for(agent)
        .into_iter()
        .filter(|e| allowed.contains(e))
        .collect()
}

fn find(id: &str) -> Result<Connector, String> {
    load()?
        .connectors
        .into_iter()
        .find(|c| c.id == id)
        .ok_or_else(|| format!("No connector called {id}"))
}

/// Opens the browser to sign in, and waits (up to 5 minutes) for it to finish.
pub fn sign_in(id: &str) -> Result<(), String> {
    let c = find(id)?;
    hearth_mcp(&["login", &c.id, &c.url]).map(|_| ())
}

fn entry_name(id: &str) -> String {
    format!("hearth-{id}")
}

fn agent_cli(agent: &str) -> Result<PathBuf, String> {
    crate::agents::find_command(agent)
        .ok_or_else(|| format!("`{agent}` isn't installed on this Mac."))
}

fn run(bin: &PathBuf, args: &[&str]) -> Result<(), String> {
    let out = Command::new(bin)
        .args(args)
        .env("PATH", crate::agents::path_env())
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "{}{}",
            String::from_utf8_lossy(&out.stderr).trim(),
            String::from_utf8_lossy(&out.stdout).trim()
        ))
    }
}

/// Adds or removes the connector in one agent's own config, through that agent's CLI.
pub fn set_agent(id: &str, agent: &str, on: bool) -> Result<(), String> {
    let mut reg = load()?;
    let c = reg
        .connectors
        .iter_mut()
        .find(|c| c.id == id)
        .ok_or_else(|| format!("No connector called {id}"))?;
    let name = entry_name(id);
    let mcp = install()?;
    let mcp = mcp.to_string_lossy().to_string();
    match agent {
        "claude" => {
            let cli = agent_cli("claude")?;
            let _ = run(&cli, &["mcp", "remove", "--scope", "user", &name]);
            if on {
                run(
                    &cli,
                    &[
                        "mcp", "add", "--scope", "user", &name, "--", &mcp, "serve", id,
                    ],
                )
                .map_err(|e| format!("Claude Code didn't accept the connector: {e}"))?;
            }
        }
        "codex" => {
            let cli = agent_cli("codex")?;
            let _ = run(&cli, &["mcp", "remove", &name]);
            if on {
                run(&cli, &["mcp", "add", &name, "--", &mcp, "serve", id])
                    .map_err(|e| format!("Codex didn't accept the connector: {e}"))?;
            }
        }
        "gemini" => {
            // Both default to the folder's own settings, so name the user-wide ones.
            let cli = agent_cli("gemini")?;
            let _ = run(&cli, &["mcp", "remove", "--scope", "user", &name]);
            if on {
                run(
                    &cli,
                    &["mcp", "add", "--scope", "user", &name, &mcp, "serve", id],
                )
                .map_err(|e| format!("Gemini CLI didn't accept the connector: {e}"))?;
            }
        }
        app if crate::apps::is_app(app) => {
            let target = crate::apps::find(app).expect("checked by is_app");
            crate::apps::set_entry(&target, &name, on.then_some(&["serve", id][..]))?;
        }
        _ => return Err(format!("Hearth can't add connectors to {agent} yet.")),
    }
    c.agents.insert(agent.to_string(), on);
    save(&reg)
}

/// Takes the connector out of every agent, forgets the sign-in and removes it.
pub fn remove(id: &str) -> Result<(), String> {
    let c = find(id)?;
    for (agent, on) in &c.agents {
        if *on {
            set_agent(id, agent, false)?;
        }
    }
    hearth_mcp(&["logout", id])?;
    let mut reg = load()?;
    reg.connectors.retain(|x| x.id != id);
    save(&reg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_retired_addresses() {
        assert_eq!(
            current_url("https://mcp.atlassian.com/v1/mcp"),
            "https://mcp.atlassian.com/v2/mcp"
        );
        assert_eq!(
            current_url("https://mcp.vercel.com"),
            "https://mcp.vercel.com"
        );
    }

    #[test]
    fn slugs() {
        assert_eq!(slug("Vercel"), "vercel");
        assert_eq!(slug("  Jira & Confluence!! "), "jira-confluence");
        assert_eq!(slug("***"), "connector");
    }
}
