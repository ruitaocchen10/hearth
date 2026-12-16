//! memory.md: the one file every agent reads.
//!
//! Hearth keeps the user's memory in `~/Hearth/memory.md` and copies it
//! into each agent's own instructions file inside a marked block. Text outside the
//! block belongs to the user and is never changed.

use serde::Serialize;
use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const BLOCK_START: &str = "<!-- hearth:memory:start -->";
pub const BLOCK_END: &str = "<!-- hearth:memory:end -->";
const BLOCK_NOTE: &str = "<!-- Copied from ~/Hearth/memory.md by Hearth. Edit it there; changes made here are overwritten. -->";

pub const TEMPLATE: &str = "# About me\n\n- [Your name and role]\n- [Where you work and what you're building]\n- [Time zone, languages, tools you use daily]\n\n# How I like to work\n\n- [How long answers should be, and the tone you want]\n- [When an agent should ask first, and when it should just act]\n- [Languages, frameworks and style you prefer]\n\n# Current projects\n\n- [Project]: [one line on what it is]\n\n# Never\n\n- [Things no agent should ever do]\n";

/// Where Hearth keeps its own files. `HEARTH_HOME` overrides it.
pub fn hearth_home() -> PathBuf {
    if let Some(dir) = std::env::var_os("HEARTH_HOME") {
        return PathBuf::from(dir);
    }
    home_dir().join("Hearth")
}

pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

/// Tests that point HEARTH_HOME somewhere else hold this, since the variable is process-wide.
#[cfg(test)]
pub static TEST_HOME_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub fn memory_path() -> PathBuf {
    hearth_home().join("memory.md")
}

/// Reads memory.md, creating it from the template the first time.
pub fn read_memory() -> io::Result<String> {
    let path = memory_path();
    if !path.exists() {
        write_atomic(&path, TEMPLATE)?;
    }
    fs::read_to_string(path)
}

pub fn write_memory(content: &str) -> io::Result<()> {
    write_atomic(&memory_path(), content)
}

/// Writes through a temp file and a rename, so a crash never leaves half a file.
pub fn write_atomic(path: &Path, content: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("hearth-tmp");
    fs::write(&tmp, content)?;
    fs::rename(&tmp, path)
}

#[derive(Debug, PartialEq)]
pub enum BlockError {
    /// A start marker without its end marker, or the markers in the wrong order.
    Malformed,
}

/// Puts `memory` into `existing` inside the Hearth block: replaces the block
/// if it is there, otherwise appends one. Everything outside the block is kept.
pub fn apply_block(existing: &str, memory: &str) -> Result<String, BlockError> {
    apply_marked(existing, memory, BLOCK_START, BLOCK_END, BLOCK_NOTE)
}

/// Puts `content` into `existing` between `start_marker` and `end_marker`, the
/// same way `apply_block` does for memory. Spaces use their own markers.
pub fn apply_marked(
    existing: &str,
    content: &str,
    start_marker: &str,
    end_marker: &str,
    note: &str,
) -> Result<String, BlockError> {
    let block = format!("{start_marker}\n{note}\n\n{}\n{end_marker}", content.trim());
    let start = existing.find(start_marker);
    let end = existing.find(end_marker);
    match (start, end) {
        (Some(s), Some(e)) if e > s => {
            let after = e + end_marker.len();
            Ok(format!("{}{}{}", &existing[..s], block, &existing[after..]))
        }
        (None, None) => {
            let trimmed = existing.trim_end();
            if trimmed.is_empty() {
                Ok(format!("{block}\n"))
            } else {
                Ok(format!("{trimmed}\n\n{block}\n"))
            }
        }
        _ => Err(BlockError::Malformed),
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SyncTarget {
    pub agent: String,
    pub path: PathBuf,
    /// The agent's config folder exists, so the agent has been set up on this Mac.
    pub available: bool,
    /// A file the user added themselves, rather than one Hearth knows.
    pub custom: bool,
}

/* ---------- files the user adds ---------- */

fn custom_files_path() -> PathBuf {
    hearth_home().join("context-files.json")
}

/// Other files the personal context is copied into, such as a project's
/// `.github/copilot-instructions.md`, kept in `~/Hearth/context-files.json`.
pub fn custom_files() -> Vec<PathBuf> {
    fs::read_to_string(custom_files_path())
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v.get("files").cloned())
        .and_then(|v| serde_json::from_value::<Vec<PathBuf>>(v).ok())
        .unwrap_or_default()
}

fn save_custom_files(files: &[PathBuf]) -> io::Result<()> {
    let text = serde_json::to_string_pretty(&serde_json::json!({ "files": files }))
        .map_err(io::Error::other)?;
    write_atomic(&custom_files_path(), &text)
}

/// `~/x` and absolute paths only: a relative path would depend on where Hearth started.
fn expand(path: &str) -> Result<PathBuf, String> {
    let path = path.trim();
    let p = if let Some(rest) = path.strip_prefix("~/") {
        home_dir().join(rest)
    } else {
        PathBuf::from(path)
    };
    if !p.is_absolute() {
        return Err("Use a full path, starting with / or ~/".into());
    }
    if p.is_dir() {
        return Err("That's a folder. Name the file inside it, such as AGENTS.md.".into());
    }
    if p.starts_with(hearth_home()) {
        return Err("That file is inside Hearth's own folder.".into());
    }
    Ok(p)
}

pub fn add_custom_file(path: &str) -> Result<PathBuf, String> {
    let p = expand(path)?;
    if !p.parent().is_some_and(Path::is_dir) {
        return Err(format!(
            "The folder {} doesn't exist.",
            p.parent().map(|d| d.display().to_string()).unwrap_or_default()
        ));
    }
    let mut files = custom_files();
    let known = sync_targets().iter().any(|t| !t.custom && t.path == p);
    if known {
        return Err("Hearth already keeps that file up to date.".into());
    }
    if !files.contains(&p) {
        files.push(p.clone());
        save_custom_files(&files).map_err(|e| format!("Could not save the list: {e}"))?;
    }
    Ok(p)
}

/// Stops copying into the file and takes Hearth's block out of it; the rest stays.
pub fn remove_custom_file(path: &str) -> Result<(), String> {
    let p = PathBuf::from(path);
    let mut files = custom_files();
    files.retain(|f| f != &p);
    save_custom_files(&files).map_err(|e| format!("Could not save the list: {e}"))?;
    match fs::read_to_string(&p) {
        Ok(text) => match remove_block(&text) {
            Some(rest) if rest != text => {
                write_atomic(&p, &rest).map_err(|e| format!("Could not update {path}: {e}"))
            }
            _ => Ok(()),
        },
        Err(_) => Ok(()),
    }
}

/// The text with Hearth's memory block taken out, or None if the markers are broken.
pub fn remove_block(existing: &str) -> Option<String> {
    match (existing.find(BLOCK_START), existing.find(BLOCK_END)) {
        (Some(s), Some(e)) if e > s => {
            let before = existing[..s].trim_end();
            let after = existing[e + BLOCK_END.len()..].trim_start();
            Some(match (before.is_empty(), after.is_empty()) {
                (true, true) => String::new(),
                (true, false) => after.to_string(),
                (false, true) => format!("{before}\n"),
                (false, false) => format!("{before}\n\n{after}"),
            })
        }
        (None, None) => Some(existing.to_string()),
        _ => None,
    }
}

/// The files each agent reads its user-wide instructions from.
pub fn sync_targets() -> Vec<SyncTarget> {
    let home = home_dir();

    let claude_dir = std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".claude"));

    // Codex reads AGENTS.override.md in preference to AGENTS.md, so write to the
    // override when the user has one; otherwise our block would be ignored.
    let codex_dir = std::env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".codex"));
    let codex_override = codex_dir.join("AGENTS.override.md");
    let codex_file = match fs::read_to_string(&codex_override) {
        Ok(text) if !text.trim().is_empty() => codex_override,
        _ => codex_dir.join("AGENTS.md"),
    };

    // Gemini CLI keeps its config in `.gemini` under GEMINI_CLI_HOME, or your home folder.
    let gemini_dir = std::env::var_os("GEMINI_CLI_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.clone())
        .join(".gemini");

    // Windsurf's global rules apply in every workspace.
    let windsurf_dir = home.join(".codeium").join("windsurf");

    let mut targets = vec![
        SyncTarget {
            agent: "Claude Code".into(),
            path: claude_dir.join("CLAUDE.md"),
            available: claude_dir.is_dir(),
            custom: false,
        },
        SyncTarget {
            agent: "Codex".into(),
            path: codex_file,
            available: codex_dir.is_dir(),
            custom: false,
        },
        SyncTarget {
            agent: "Gemini CLI".into(),
            path: gemini_dir.join("GEMINI.md"),
            available: gemini_dir.is_dir(),
            custom: false,
        },
        SyncTarget {
            agent: "Windsurf".into(),
            path: windsurf_dir.join("memories").join("global_rules.md"),
            available: windsurf_dir.is_dir(),
            custom: false,
        },
    ];
    targets.extend(custom_files().into_iter().map(|path| SyncTarget {
        agent: path
            .strip_prefix(&home)
            .map(|p| format!("~/{}", p.display()))
            .unwrap_or_else(|_| path.display().to_string()),
        available: path.parent().is_some_and(Path::is_dir),
        custom: true,
        path,
    }));
    targets
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncResult {
    pub agent: String,
    pub path: String,
    /// "updated", "unchanged", "skipped" or "error"
    pub status: String,
    pub detail: Option<String>,
    pub backup: Option<String>,
    pub custom: bool,
}

/// Copies memory into every available agent. `backed_up` holds the files already
/// backed up during this run of the app, so each is backed up once, before its
/// first change.
pub fn sync_all(
    memory: &str,
    targets: &[SyncTarget],
    backed_up: &mut HashSet<PathBuf>,
) -> Vec<SyncResult> {
    targets
        .iter()
        .map(|t| sync_one(memory, t, backed_up))
        .collect()
}

fn sync_one(memory: &str, target: &SyncTarget, backed_up: &mut HashSet<PathBuf>) -> SyncResult {
    let mut result = SyncResult {
        agent: target.agent.clone(),
        path: target.path.display().to_string(),
        status: "skipped".into(),
        detail: None,
        backup: None,
        custom: target.custom,
    };
    if !target.available {
        result.detail = Some(if target.custom {
            "Its folder is gone".into()
        } else {
            "Not set up on this Mac".into()
        });
        return result;
    }
    let existing = match fs::read_to_string(&target.path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => return error(result, format!("Could not read the file: {e}")),
    };
    let updated =
        match apply_block(&existing, memory) {
            Ok(text) => text,
            Err(BlockError::Malformed) => return error(
                result,
                "The Hearth markers in this file are broken. Fix or remove them, then sync again."
                    .into(),
            ),
        };
    if updated == existing {
        result.status = "unchanged".into();
        return result;
    }
    if !existing.is_empty() && !backed_up.contains(&target.path) {
        match backup(&target.path, &existing) {
            Ok(path) => {
                backed_up.insert(target.path.clone());
                result.backup = Some(path.display().to_string());
            }
            Err(e) => {
                return error(
                    result,
                    format!("Could not back up the file, so it was left alone: {e}"),
                );
            }
        }
    }
    if let Err(e) = write_atomic(&target.path, &updated) {
        return error(result, format!("Could not write the file: {e}"));
    }
    result.status = "updated".into();
    result
}

fn error(mut result: SyncResult, detail: String) -> SyncResult {
    result.status = "error".into();
    result.detail = Some(detail);
    result
}

pub fn backup(path: &Path, content: &str) -> io::Result<PathBuf> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let parent = path
        .parent()
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().trim_start_matches('.').to_string())
        .unwrap_or_default();
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let dest = hearth_home()
        .join("backups")
        .join(format!("{stamp}-{parent}-{name}"));
    write_atomic(&dest, content)?;
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appends_block_to_empty_file() {
        let out = apply_block("", "hello").unwrap();
        assert!(out.starts_with(BLOCK_START));
        assert!(out.contains("\nhello\n"));
        assert!(out.trim_end().ends_with(BLOCK_END));
    }

    #[test]
    fn appends_block_after_user_text() {
        let out = apply_block("# Mine\nkeep me\n", "hello").unwrap();
        assert!(out.starts_with("# Mine\nkeep me\n\n"));
        assert!(out.contains("hello"));
    }

    #[test]
    fn replaces_only_the_block() {
        let first = apply_block("before\n", "old").unwrap();
        let with_after = format!("{first}after\n");
        let out = apply_block(&with_after, "new").unwrap();
        assert!(out.starts_with("before\n"));
        assert!(out.ends_with("after\n"));
        assert!(out.contains("new"));
        assert!(!out.contains("old"));
        assert_eq!(out.matches(BLOCK_START).count(), 1);
    }

    #[test]
    fn same_memory_is_a_no_op() {
        let once = apply_block("x\n", "m").unwrap();
        assert_eq!(apply_block(&once, "m").unwrap(), once);
    }

    #[test]
    fn refuses_broken_markers() {
        assert_eq!(
            apply_block(&format!("{BLOCK_START}\nno end"), "m"),
            Err(BlockError::Malformed)
        );
        assert_eq!(
            apply_block(&format!("{BLOCK_END}\n{BLOCK_START}"), "m"),
            Err(BlockError::Malformed)
        );
    }

    #[test]
    fn sync_skips_missing_agents_and_backs_up_once() {
        let dir = std::env::temp_dir().join(format!("sb-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("agent")).unwrap();
        let _home = TEST_HOME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: every test that touches HEARTH_HOME holds TEST_HOME_LOCK.
        unsafe { std::env::set_var("HEARTH_HOME", dir.join("home")) };
        let file = dir.join("agent").join("CLAUDE.md");
        fs::write(&file, "mine\n").unwrap();
        let targets = vec![
            SyncTarget {
                agent: "A".into(),
                path: file.clone(),
                available: true,
                custom: false,
            },
            SyncTarget {
                agent: "B".into(),
                path: dir.join("missing/AGENTS.md"),
                available: false,
                custom: false,
            },
        ];
        let mut backed = HashSet::new();
        let r = sync_all("m1", &targets, &mut backed);
        assert_eq!(r[0].status, "updated");
        assert!(r[0].backup.is_some());
        assert_eq!(r[1].status, "skipped");
        let r2 = sync_all("m2", &targets, &mut backed);
        assert_eq!(r2[0].status, "updated");
        assert!(r2[0].backup.is_none());
        let r3 = sync_all("m2", &targets, &mut backed);
        assert_eq!(r3[0].status, "unchanged");
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.starts_with("mine\n") && text.contains("m2"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn removes_only_the_block() {
        let with = apply_block("mine\n", "m").unwrap();
        assert_eq!(remove_block(&with).unwrap(), "mine\n");
        let around = format!("top\n\n{}\nbottom\n", apply_block("", "m").unwrap().trim());
        assert_eq!(remove_block(&around).unwrap(), "top\n\nbottom\n");
        assert_eq!(remove_block(&apply_block("", "m").unwrap()).unwrap(), "");
        assert_eq!(remove_block("plain").unwrap(), "plain");
        assert!(remove_block(BLOCK_START).is_none());
    }

    #[test]
    fn custom_files_are_added_synced_and_removed() {
        let _home = TEST_HOME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("hearth-custom-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("proj")).unwrap();
        // SAFETY: every test that touches HEARTH_HOME holds TEST_HOME_LOCK.
        unsafe { std::env::set_var("HEARTH_HOME", dir.join("home")) };

        assert!(add_custom_file("relative/AGENTS.md").is_err());
        assert!(add_custom_file(&dir.join("proj").display().to_string()).is_err());
        assert!(add_custom_file(&dir.join("nope/AGENTS.md").display().to_string()).is_err());
        let file = dir.join("proj/AGENTS.md");
        fs::write(&file, "project notes\n").unwrap();
        add_custom_file(&file.display().to_string()).unwrap();
        add_custom_file(&file.display().to_string()).unwrap();
        assert_eq!(custom_files(), vec![file.clone()]);

        let target = sync_targets().into_iter().find(|t| t.custom).unwrap();
        assert!(target.available);
        let r = sync_all("about me", &[target], &mut HashSet::new());
        assert_eq!(r[0].status, "updated");
        assert!(r[0].custom);
        assert!(fs::read_to_string(&file).unwrap().contains("about me"));

        remove_custom_file(&file.display().to_string()).unwrap();
        assert!(custom_files().is_empty());
        assert_eq!(fs::read_to_string(&file).unwrap(), "project notes\n");
        fs::remove_dir_all(&dir).unwrap();
    }
}
