//! Spaces: projects that keep their own instructions, memory, files, connectors
//! and task history (docs/spaces.md).
//!
//! Each space is a folder in `~/Hearth/spaces/<id>/`:
//!
//! ```text
//! space.json        name, default agent, connectors, memory mode, scheduled jobs
//! jobs-state.json   when each job last ran (see jobs.rs)
//! instructions.md   how agents should work here; the user's own text
//! files/            tasks run here
//!   MEMORY.md       what the space has learned
//!   CLAUDE.md       ┐ Hearth writes the instructions into a marked block in
//!   AGENTS.md       │ each, which Claude Code, Codex and Gemini CLI read on
//!   GEMINI.md       ┘ their own
//! history/          one JSON file per task
//! ```
//!
//! Text outside the marked block in these files is the user's and is
//! never changed.

use crate::memory::{BlockError, apply_marked, hearth_home, write_atomic};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const BLOCK_START: &str = "<!-- hearth:space:start -->";
const BLOCK_END: &str = "<!-- hearth:space:end -->";
const BLOCK_NOTE: &str = "<!-- Written by Hearth from this space's instructions. Edit them in Hearth; changes made here are overwritten. -->";

pub const INSTRUCTIONS_TEMPLATE: &str = "# What this space is for\n\n- [The goal, in a sentence or two]\n\n# How to work here\n\n- [Tone, format, rules]\n- [What to ask me before doing]\n";
pub const MEMORY_TEMPLATE: &str =
    "# Memory\n\nWhat this space has learned: decisions, facts, preferences, what worked.\n";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MemoryMode {
    /// Agents add to MEMORY.md themselves.
    #[default]
    Direct,
    /// Agents suggest additions at the end of their answer; the user decides.
    Suggest,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Space {
    pub id: String,
    pub name: String,
    /// "auto", "claude", "codex", "gemini", "muse" or "local". None means Auto.
    #[serde(default)]
    pub default_agent: Option<String>,
    /// Ids of the connectors this space's tasks may use. None until switched on.
    #[serde(default)]
    pub connectors: Vec<String>,
    #[serde(default)]
    pub memory_mode: MemoryMode,
    #[serde(default)]
    pub created_at: u64,
    /// Prompts that run on a schedule in this space.
    #[serde(default)]
    pub jobs: Vec<crate::jobs::Job>,
}

pub fn spaces_dir() -> PathBuf {
    hearth_home().join("spaces")
}

/// Ids are made by Hearth from the name, but they also come back from the UI,
/// so anything that could step outside the spaces folder is refused.
fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 80
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn dir(id: &str) -> Result<PathBuf, String> {
    if !valid_id(id) {
        return Err(format!("Not a space id: {id}"));
    }
    let d = spaces_dir().join(id);
    if !d.join("space.json").is_file() {
        return Err("That space no longer exists".into());
    }
    Ok(d)
}

/// The space's own folder, `~/Hearth/spaces/<id>`.
pub fn space_dir(id: &str) -> Result<PathBuf, String> {
    dir(id)
}

pub fn read(id: &str) -> Result<Space, String> {
    read_space(&dir(id)?).ok_or_else(|| "Could not read the space".into())
}

pub fn files_dir(id: &str) -> Result<PathBuf, String> {
    Ok(dir(id)?.join("files"))
}

/// Milliseconds since 1970, which is also what the UI's Date.now() uses.
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// "Social media" → "social-media"; a name with no letters or digits → "space".
pub fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.trim().to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-');
    let out: String = out.chars().take(60).collect();
    if out.is_empty() { "space".into() } else { out }
}

fn read_space(d: &Path) -> Option<Space> {
    let text = fs::read_to_string(d.join("space.json")).ok()?;
    serde_json::from_str(&text).ok()
}

fn write_space(s: &Space) -> Result<(), String> {
    let path = spaces_dir().join(&s.id).join("space.json");
    let text = serde_json::to_string_pretty(s).map_err(|e| e.to_string())?;
    write_atomic(&path, &text).map_err(|e| format!("Could not save the space: {e}"))
}

pub fn list() -> Vec<Space> {
    let Ok(entries) = fs::read_dir(spaces_dir()) else {
        return vec![];
    };
    let mut spaces: Vec<Space> = entries
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| read_space(&e.path()))
        .collect();
    spaces.sort_by(|a, b| a.created_at.cmp(&b.created_at).then(a.id.cmp(&b.id)));
    spaces
}

pub fn create(name: &str) -> Result<Space, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Give the space a name".into());
    }
    let base = slug(name);
    let mut id = base.clone();
    let mut n = 2;
    while spaces_dir().join(&id).exists() {
        id = format!("{base}-{n}");
        n += 1;
    }
    let d = spaces_dir().join(&id);
    let write = |p: PathBuf, text: &str| {
        write_atomic(&p, text).map_err(|e| format!("Could not create the space: {e}"))
    };
    fs::create_dir_all(d.join("files")).map_err(|e| format!("Could not create the space: {e}"))?;
    fs::create_dir_all(d.join("history"))
        .map_err(|e| format!("Could not create the space: {e}"))?;
    write(d.join("instructions.md"), INSTRUCTIONS_TEMPLATE)?;
    write(d.join("files").join("MEMORY.md"), MEMORY_TEMPLATE)?;
    let space = Space {
        id,
        name: name.to_string(),
        default_agent: None,
        connectors: vec![],
        memory_mode: MemoryMode::Direct,
        created_at: now(),
        jobs: vec![],
    };
    write_space(&space)?;
    Ok(space)
}

/// Saves the space's settings. The id and creation time can't change.
pub fn update(space: Space) -> Result<Space, String> {
    let d = dir(&space.id)?;
    let current = read_space(&d).ok_or("Could not read the space")?;
    let name = space.name.trim();
    if name.is_empty() {
        return Err("Give the space a name".into());
    }
    crate::jobs::validate(&space.jobs)?;
    let mut next = Space {
        name: name.to_string(),
        created_at: current.created_at,
        ..space
    };
    // A job counts from when it was made, so it doesn't fire for a time already past.
    for j in &mut next.jobs {
        if j.created_at == 0 {
            j.created_at = now();
        }
    }
    write_space(&next)?;
    Ok(next)
}

/// Moves the space to `~/Hearth/trash/`, so a delete can be undone by hand.
pub fn delete(id: &str) -> Result<(), String> {
    let d = dir(id)?;
    let trash = hearth_home().join("trash").join("spaces");
    fs::create_dir_all(&trash).map_err(|e| format!("Could not delete the space: {e}"))?;
    fs::rename(&d, trash.join(format!("{id}-{}", now())))
        .map_err(|e| format!("Could not delete the space: {e}"))
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Doc {
    Instructions,
    Memory,
}

fn doc_path(id: &str, doc: Doc) -> Result<PathBuf, String> {
    let d = dir(id)?;
    Ok(match doc {
        Doc::Instructions => d.join("instructions.md"),
        Doc::Memory => d.join("files").join("MEMORY.md"),
    })
}

pub fn read_doc(id: &str, doc: Doc) -> Result<String, String> {
    match fs::read_to_string(doc_path(id, doc)?) {
        Ok(text) => Ok(text),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(format!("Could not read the file: {e}")),
    }
}

pub fn write_doc(id: &str, doc: Doc, content: &str) -> Result<(), String> {
    write_atomic(&doc_path(id, doc)?, content).map_err(|e| format!("Could not save the file: {e}"))
}

/// What goes in the marked block: the space's instructions, how to use its memory,
/// and how to propose changes to the space's setup. `available` is every connector
/// set up in Hearth, as (id, name).
pub fn block(space: &Space, instructions: &str, available: &[(String, String)]) -> String {
    let memory = match space.memory_mode {
        MemoryMode::Direct => {
            "This space's memory is in MEMORY.md in this folder. Read it before you start. When you learn something worth keeping for later tasks here (a decision, a fact, a preference, what worked or didn't), add it to MEMORY.md as a short bullet. Don't remove or rewrite what's already there unless asked."
        }
        MemoryMode::Suggest => {
            "This space's memory is in MEMORY.md in this folder. Read it before you start, but don't edit it. If you learn something worth keeping for later tasks here, propose it with `memoryAdd` (see below); the user decides what to add."
        }
    };
    let agent = match space.default_agent.as_deref() {
        None | Some("auto") => "auto",
        Some(a) => a,
    };
    let mode = match space.memory_mode {
        MemoryMode::Direct => "direct",
        MemoryMode::Suggest => "suggest",
    };
    let name_of = |id: &str| {
        available
            .iter()
            .find(|(i, _)| i == id)
            .map(|(_, n)| format!("{id} ({n})"))
            .unwrap_or_else(|| id.to_string())
    };
    let allowed = if space.connectors.is_empty() {
        "none".to_string()
    } else {
        space
            .connectors
            .iter()
            .map(|c| name_of(c))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let all = if available.is_empty() {
        "none".to_string()
    } else {
        available
            .iter()
            .map(|(i, n)| format!("{i} ({n})"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let jobs = if space.jobs.is_empty() {
        "none".to_string()
    } else {
        space
            .jobs
            .iter()
            .map(|j| {
                format!(
                    "\n  - {}{}: {}",
                    j.name,
                    if j.enabled { "" } else { " (paused)" },
                    serde_json::to_string(&j.schedule).unwrap_or_default()
                )
            })
            .collect()
    };
    format!(
        r#"# Space: {name}

You're working in a Hearth space: a project with its own instructions and memory. This folder holds its files.

## Instructions

{instructions}

## Memory

{memory}

## This space's setup

- Default agent: {agent}
- Connectors allowed here: {allowed}
- Connectors set up in Hearth: {all}
- Memory: {mode}
- Scheduled jobs: {jobs}

Don't edit CLAUDE.md, AGENTS.md, GEMINI.md or Hearth's settings files to change this. When the user asks to change how this space is set up, or you're proposing memory additions, end your answer with one fenced block in this exact form, including only the keys that change:

```hearth-space
{{"defaultAgent": "auto" | "claude" | "codex" | "gemini" | "muse" | "local",
 "connectors": ["<every connector id that should be allowed, from the list above>"],
 "memoryMode": "direct" | "suggest",
 "instructions": "<the complete new instructions>",
 "memoryAdd": ["<a short bullet to add to MEMORY.md>"],
 "jobAdd": [{{"name": "<short name>", "prompt": "<what the agent should do each time, written as a complete request>",
   "schedule": {{"every": "day", "time": "08:00"}} | {{"every": "weekdays", "time": "08:00"}} | {{"every": "week", "day": 0, "time": "09:00"}} | {{"every": "hours", "hours": 3}},
   "allowEdits": true | false}}]}}
```

`jobAdd` adds scheduled jobs, which run in this space on the user's Mac while Hearth is open. Times are 24-hour local time; `day` 0 is Monday. A job that should save its work to files here needs `"allowEdits": true`.

Hearth shows it to the user as a change they can apply or discard, so say in plain words what you're proposing too. Nothing changes until they apply it."#,
        name = space.name,
        instructions = instructions.trim(),
    )
}

/// Writes the space's block into CLAUDE.md, AGENTS.md and GEMINI.md in its files folder and
/// returns that folder, where its tasks run.
pub fn prepare(id: &str) -> Result<(Space, PathBuf), String> {
    let d = dir(id)?;
    let space = read_space(&d).ok_or("Could not read the space")?;
    let files = d.join("files");
    fs::create_dir_all(&files).map_err(|e| format!("Could not open the space's folder: {e}"))?;
    let content = block(
        &space,
        &read_doc(id, Doc::Instructions)?,
        &crate::connectors::names(),
    );
    for name in ["CLAUDE.md", "AGENTS.md", "GEMINI.md"] {
        let path = files.join(name);
        let existing = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(format!("Could not read {name}: {e}")),
        };
        let updated = apply_marked(&existing, &content, BLOCK_START, BLOCK_END, BLOCK_NOTE)
            .map_err(|BlockError::Malformed| {
                format!(
                    "The Hearth markers in {} are broken. Fix or remove them, then try again.",
                    path.display()
                )
            })?;
        if updated != existing {
            write_atomic(&path, &updated).map_err(|e| format!("Could not write {name}: {e}"))?;
        }
    }
    Ok((space, files))
}

/* ---------- task history ---------- */

fn valid_conversation_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// Tasks in a space keep their history in the space; others in `~/Hearth/history/`.
fn history_dir(space: Option<&str>) -> Result<PathBuf, String> {
    match space {
        Some(id) => Ok(dir(id)?.join("history")),
        None => Ok(hearth_home().join("history")),
    }
}

/// Saves one task, as the UI holds it.
pub fn save_conversation(space: Option<&str>, conversation: &Value) -> Result<(), String> {
    let id = conversation
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !valid_conversation_id(id) {
        return Err("Not a task id".into());
    }
    let path = history_dir(space)?.join(format!("{id}.json"));
    let text = serde_json::to_string(conversation).map_err(|e| e.to_string())?;
    write_atomic(&path, &text).map_err(|e| format!("Could not save the task: {e}"))
}

/// Every saved task, in spaces and out.
pub fn list_conversations() -> Vec<Value> {
    let mut dirs = vec![hearth_home().join("history")];
    dirs.extend(
        list()
            .iter()
            .map(|s| spaces_dir().join(&s.id).join("history")),
    );
    dirs.iter()
        .filter_map(|d| fs::read_dir(d).ok())
        .flat_map(|entries| entries.flatten())
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| fs::read_to_string(e.path()).ok())
        .filter_map(|text| serde_json::from_str(&text).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::TEST_HOME_LOCK;

    fn with_home<T>(f: impl FnOnce(&Path) -> T) -> T {
        let _guard = TEST_HOME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!(
            "hearth-spaces-test-{}-{}",
            std::process::id(),
            now()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        // SAFETY: every test that touches HEARTH_HOME holds TEST_HOME_LOCK.
        unsafe { std::env::set_var("HEARTH_HOME", &dir) };
        let out = f(&dir);
        let _ = fs::remove_dir_all(&dir);
        out
    }

    #[test]
    fn slugs() {
        assert_eq!(slug("Social media"), "social-media");
        assert_eq!(slug("  Workouts!! 2027 "), "workouts-2027");
        assert_eq!(slug("✨"), "space");
    }

    #[test]
    fn refuses_ids_that_leave_the_folder() {
        assert!(!valid_id("../x"));
        assert!(!valid_id("a/b"));
        assert!(!valid_id(""));
        assert!(valid_id("social-media-2"));
        assert!(!valid_conversation_id("../../etc"));
    }

    #[test]
    fn create_list_update_delete() {
        with_home(|home| {
            let a = create("Social media").unwrap();
            let b = create("Social media").unwrap();
            assert_eq!(a.id, "social-media");
            assert_eq!(b.id, "social-media-2");
            assert!(home.join("spaces/social-media/files/MEMORY.md").is_file());
            assert_eq!(
                read_doc(&a.id, Doc::Instructions).unwrap(),
                INSTRUCTIONS_TEMPLATE
            );

            let renamed = update(Space {
                name: "Socials".into(),
                connectors: vec!["buffer".into()],
                ..a.clone()
            })
            .unwrap();
            assert_eq!(renamed.created_at, a.created_at);
            assert_eq!(
                list().iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
                ["Socials", "Social media"]
            );

            delete(&a.id).unwrap();
            assert_eq!(list().len(), 1);
            assert!(
                home.join("trash/spaces")
                    .read_dir()
                    .unwrap()
                    .next()
                    .is_some()
            );
        });
    }

    #[test]
    fn prepare_writes_the_block_and_keeps_the_users_text() {
        with_home(|_| {
            let s = create("Workouts").unwrap();
            write_doc(&s.id, Doc::Instructions, "Three sessions a week.").unwrap();
            let files = files_dir(&s.id).unwrap();
            fs::write(files.join("CLAUDE.md"), "My own notes.\n").unwrap();

            let (_, cwd) = prepare(&s.id).unwrap();
            assert_eq!(cwd, files);
            let claude = fs::read_to_string(files.join("CLAUDE.md")).unwrap();
            assert!(claude.starts_with("My own notes.\n\n<!-- hearth:space:start -->"));
            assert!(claude.contains("Three sessions a week."));
            assert!(claude.contains("add it to MEMORY.md"));
            assert!(
                fs::read_to_string(files.join("AGENTS.md"))
                    .unwrap()
                    .contains("# Space: Workouts")
            );

            // A second run replaces the block rather than adding another.
            update(Space {
                memory_mode: MemoryMode::Suggest,
                ..s.clone()
            })
            .unwrap();
            prepare(&s.id).unwrap();
            let claude = fs::read_to_string(files.join("CLAUDE.md")).unwrap();
            assert_eq!(claude.matches(BLOCK_START).count(), 1);
            assert!(claude.contains("propose it with `memoryAdd`"));
            assert!(claude.contains("- Memory: suggest"));
        });
    }

    #[test]
    fn block_describes_the_setup_and_how_to_change_it() {
        let space = Space {
            id: "launch".into(),
            name: "Launch".into(),
            default_agent: Some("codex".into()),
            connectors: vec!["notion".into()],
            memory_mode: MemoryMode::Direct,
            created_at: 0,
            jobs: vec![],
        };
        let available = vec![
            ("notion".to_string(), "Notion".to_string()),
            ("linear".to_string(), "Linear".to_string()),
        ];
        let text = block(&space, "Be brief.", &available);
        assert!(text.contains("- Default agent: codex"));
        assert!(text.contains("- Connectors allowed here: notion (Notion)"));
        assert!(text.contains("- Connectors set up in Hearth: notion (Notion), linear (Linear)"));
        assert!(text.contains("```hearth-space"));
        let none = block(
            &Space {
                connectors: vec![],
                default_agent: None,
                ..space
            },
            "",
            &[],
        );
        assert!(none.contains("- Default agent: auto") && none.contains("allowed here: none"));
    }

    #[test]
    fn history_is_kept_per_space() {
        with_home(|home| {
            let s = create("Jobs").unwrap();
            save_conversation(
                Some(&s.id),
                &serde_json::json!({ "id": "a1", "spaceId": s.id }),
            )
            .unwrap();
            save_conversation(None, &serde_json::json!({ "id": "b2" })).unwrap();
            assert!(home.join("spaces/jobs/history/a1.json").is_file());
            assert!(home.join("history/b2.json").is_file());
            let mut ids: Vec<String> = list_conversations()
                .iter()
                .map(|c| c["id"].as_str().unwrap().to_string())
                .collect();
            ids.sort();
            assert_eq!(ids, ["a1", "b2"]);
            assert!(save_conversation(None, &serde_json::json!({ "id": "../x" })).is_err());
        });
    }
}
