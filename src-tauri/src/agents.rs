//! Finds the agent CLIs installed on this Mac.
//!
//! Apps opened from the Finder don't get the PATH your terminal has, so we ask
//! your login shell for it once and add the usual install folders.

use serde::Serialize;
use std::collections::HashSet;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentStatus {
    pub id: String,
    pub name: String,
    pub command: String,
    pub installed: bool,
    pub path: Option<String>,
}

const AGENTS: [(&str, &str, &str); 4] = [
    ("claude", "Claude Code", "claude"),
    ("codex", "Codex", "codex"),
    ("gemini", "Gemini CLI", "gemini"),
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
    search_dirs()
        .iter()
        .map(|d| d.join(cmd))
        .find(is_executable)
}

fn is_executable(path: &PathBuf) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path)
        .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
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
    // A login shell first; an interactive one adds what's only set in .zshrc,
    // but some setups make it slow or hang, so each try gets a short time limit.
    let mut paths: Vec<String> = Vec::new();
    for flags in ["-lc", "-ilc"] {
        if let Some(p) = run_with_timeout(&shell, flags, Duration::from_secs(3)) {
            paths.push(p);
        }
    }
    if paths.is_empty() {
        None
    } else {
        Some(paths.join(":"))
    }
}

fn run_with_timeout(shell: &str, flags: &str, limit: Duration) -> Option<String> {
    let mut child = Command::new(shell)
        .args([flags, "printf '%s' \"$PATH\""])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) => return None,
            Ok(None) if start.elapsed() < limit => std::thread::sleep(Duration::from_millis(25)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let mut out = String::new();
    child.stdout.take()?.read_to_string(&mut out).ok()?;
    // Interactive shells can print banners first; the PATH is the last line.
    out.lines()
        .last()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
}

/// Looks up the PATH now, off the main thread, so the first task doesn't wait for it.
pub fn warm_up() {
    std::thread::spawn(|| {
        search_dirs();
    });
}

/// A PATH for the agents we start, so they can find node, git and the rest the
/// way they would in your terminal.
pub fn path_env() -> std::ffi::OsString {
    std::env::join_paths(search_dirs().iter()).unwrap_or_default()
}
