//! Finds the agent CLIs installed on this Mac.
//!
//! Apps opened from the Finder don't get the PATH your terminal has, so we ask
//! your login shell for it once and add the usual install folders.

use serde::Serialize;
use std::collections::HashSet;
use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentStatus {
    pub id: String,
    pub name: String,
    pub command: String,
    pub installed: bool,
    pub path: Option<String>,
}

const AGENTS: [(&str, &str, &str); 3] = [
    ("claude", "Claude Code", "claude"),
    ("codex", "Codex", "codex"),
    ("muse", "Muse Code", "muse"),
];

pub fn detect() -> Vec<AgentStatus> {
    AGENTS
        .iter()
        .map(|(id, name, cmd)| {
            let found = find_command(cmd);
            AgentStatus {
                id: id.to_string(),
                name: name.to_string(),
                command: cmd.to_string(),
                installed: found.is_some(),
                path: found.map(|p| p.display().to_string()),
            }
        })
        .collect()
}

pub fn find_command(cmd: &str) -> Option<PathBuf> {
    search_dirs().iter().map(|d| d.join(cmd)).find(|p| is_executable(p))
}

fn is_executable(path: &PathBuf) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0).unwrap_or(false)
}

fn search_dirs() -> &'static Vec<PathBuf> {
    static DIRS: OnceLock<Vec<PathBuf>> = OnceLock::new();
    DIRS.get_or_init(|| {
        let home = crate::memory::home_dir();
        let mut raw: Vec<PathBuf> = Vec::new();
        if let Some(p) = login_shell_path() {
            raw.extend(std::env::split_paths(&p));
        }
        if let Some(p) = std::env::var_os("PATH") {
            raw.extend(std::env::split_paths(&p));
        }
        for d in [".local/bin", ".npm-global/bin", ".bun/bin", ".cargo/bin"] {
            raw.push(home.join(d));
        }
        for d in ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"] {
            raw.push(PathBuf::from(d));
        }
        let mut seen = HashSet::new();
        raw.into_iter().filter(|d| seen.insert(d.clone())).collect()
    })
}

fn login_shell_path() -> Option<String> {
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
    let out = Command::new(shell).args(["-ilc", "printf '%s' \"$PATH\""]).output().ok()?;
    if !out.status.success() {
        return None;
    }
    // Interactive shells can print banners first; the PATH is the last line.
    let text = String::from_utf8_lossy(&out.stdout);
    text.lines().last().map(|l| l.trim().to_string()).filter(|l| !l.is_empty())
}
