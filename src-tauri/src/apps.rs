//! Apps that Hearth reaches over MCP rather than through an instruction file:
//! Cursor, Claude Desktop, Windsurf and VS Code.
//!
//! Each keeps a JSON file listing the MCP servers it starts. Hearth adds its
//! own entries there: `hearth-context`, which serves the personal context
//! (`hearth-mcp context`), and `hearth-<id>` for each connector switched on for
//! the app (`hearth-mcp serve <id>`). Entries are read back from the file
//! itself, so what Hearth shows is always what the app will load. Everything
//! else in the file is left as it was, and the file is backed up before
//! Hearth first changes it.

use crate::memory::{backup, hearth_home, home_dir, write_atomic};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const CONTEXT_ENTRY: &str = "hearth-context";

/// How an app shapes the entries in its file.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Shape {
    /// `{"mcpServers": {"name": {"command": …, "args": […]}}}`
    McpServers,
    /// VS Code: `{"servers": {"name": {"type": "stdio", "command": …, "args": […]}}}`
    VsCode,
}

#[derive(Debug, Clone)]
pub struct App {
    pub id: &'static str,
    pub name: &'static str,
    config: PathBuf,
    shape: Shape,
    /// Folders whose presence means the app is installed or has been used here.
    signs: Vec<PathBuf>,
}

pub fn all() -> Vec<App> {
    let home = home_dir();
    let support = home.join("Library/Application Support");
    vec![
        App {
            id: "cursor",
            name: "Cursor",
            config: home.join(".cursor/mcp.json"),
            shape: Shape::McpServers,
            signs: vec![home.join(".cursor"), "/Applications/Cursor.app".into()],
        },
        App {
            id: "claude-desktop",
            name: "Claude Desktop",
            config: support.join("Claude/claude_desktop_config.json"),
            shape: Shape::McpServers,
            signs: vec![support.join("Claude"), "/Applications/Claude.app".into()],
        },
        App {
            id: "windsurf",
            name: "Windsurf",
            config: home.join(".codeium/windsurf/mcp_config.json"),
            shape: Shape::McpServers,
            signs: vec![
                home.join(".codeium/windsurf"),
                "/Applications/Windsurf.app".into(),
            ],
        },
        App {
            id: "vscode",
            name: "VS Code",
            config: support.join("Code/User/mcp.json"),
            shape: Shape::VsCode,
            signs: vec![
                support.join("Code/User"),
                "/Applications/Visual Studio Code.app".into(),
            ],
        },
    ]
}

pub fn find(id: &str) -> Option<App> {
    all().into_iter().find(|a| a.id == id)
}

pub fn is_app(id: &str) -> bool {
    find(id).is_some()
}

impl App {
    fn found(&self) -> bool {
        self.signs.iter().any(|p| p.exists())
    }

    fn key(&self) -> &'static str {
        match self.shape {
            Shape::McpServers => "mcpServers",
            Shape::VsCode => "servers",
        }
    }
}

/// Files backed up during this run of the app, so each is backed up once.
static BACKED_UP: Mutex<Option<HashSet<PathBuf>>> = Mutex::new(None);

fn read_config(path: &Path) -> Result<Map<String, Value>, String> {
    match fs::read_to_string(path) {
        Ok(text) if text.trim().is_empty() => Ok(Map::new()),
        Ok(text) => match serde_json::from_str::<Value>(&text) {
            Ok(Value::Object(m)) => Ok(m),
            _ => Err(format!(
                "{} isn't plain JSON (it may have comments), so Hearth left it alone. Add the entry by hand, or fix the file and try again.",
                path.display()
            )),
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Map::new()),
        Err(e) => Err(format!("Could not read {}: {e}", path.display())),
    }
}

/// The entry for one server: hearth-mcp with these arguments. `HEARTH_HOME` is
/// passed on when Hearth keeps its files somewhere other than ~/Hearth, since
/// apps don't start hearth-mcp with Hearth's environment.
fn entry(shape: Shape, bin: &Path, args: &[&str]) -> Value {
    let mut e = Map::new();
    if shape == Shape::VsCode {
        e.insert("type".into(), json!("stdio"));
    }
    e.insert("command".into(), json!(bin.display().to_string()));
    e.insert("args".into(), json!(args));
    if hearth_home() != home_dir().join("Hearth") {
        e.insert(
            "env".into(),
            json!({ "HEARTH_HOME": hearth_home().display().to_string() }),
        );
    }
    Value::Object(e)
}

/// Adds (`args` is Some) or removes (`args` is None) one of Hearth's entries
/// in an app's file. Nothing is written when the entry is already as asked.
pub fn set_entry(app: &App, name: &str, args: Option<&[&str]>) -> Result<(), String> {
    let mut config = read_config(&app.config)?;
    let before = Value::Object(config.clone());
    let servers = config
        .entry(app.key())
        .or_insert_with(|| Value::Object(Map::new()));
    let Value::Object(servers) = servers else {
        return Err(format!(
            "\"{}\" in {} isn't a list of servers, so Hearth left the file alone.",
            app.key(),
            app.config.display()
        ));
    };
    match args {
        Some(args) => {
            let bin = crate::connectors::install()?;
            servers.insert(name.to_string(), entry(app.shape, &bin, args));
        }
        None => {
            servers.remove(name);
        }
    }
    let after = Value::Object(config);
    if after == before {
        return Ok(());
    }
    if let Ok(existing) = fs::read_to_string(&app.config)
        && !existing.trim().is_empty()
    {
        let mut guard = BACKED_UP.lock().map_err(|_| "Hearth is busy, try again")?;
        let done = guard.get_or_insert_with(HashSet::new);
        if !done.contains(&app.config) {
            backup(&app.config, &existing).map_err(|e| {
                format!(
                    "Could not back up {}, so it was left alone: {e}",
                    app.config.display()
                )
            })?;
            done.insert(app.config.clone());
        }
    }
    let text = serde_json::to_string_pretty(&after).map_err(|e| e.to_string())?;
    write_atomic(&app.config, &format!("{text}\n"))
        .map_err(|e| format!("Could not write {}: {e}", app.config.display()))
}

fn has_entry(app: &App, name: &str) -> bool {
    read_config(&app.config)
        .ok()
        .and_then(|c| c.get(app.key()).and_then(|s| s.get(name)).cloned())
        .is_some()
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppView {
    pub id: String,
    pub name: String,
    /// Installed, or set up on this Mac at some point.
    pub found: bool,
    pub config_path: String,
    /// The app is set to load the personal context.
    pub context: bool,
    /// Why Hearth can't change the app's file, if it can't.
    pub error: Option<String>,
}

pub fn list() -> Vec<AppView> {
    all()
        .into_iter()
        .map(|a| AppView {
            id: a.id.into(),
            name: a.name.into(),
            found: a.found(),
            config_path: a.config.display().to_string(),
            context: has_entry(&a, CONTEXT_ENTRY),
            error: read_config(&a.config).err(),
        })
        .collect()
}

pub fn set_context(id: &str, on: bool) -> Result<(), String> {
    let app = find(id).ok_or_else(|| format!("Hearth doesn't know the app {id}"))?;
    set_entry(&app, CONTEXT_ENTRY, on.then_some(&["context"][..]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::TEST_HOME_LOCK;

    fn test_app(dir: &Path, shape: Shape) -> App {
        App {
            id: "test",
            name: "Test",
            config: dir.join("app/mcp.json"),
            shape,
            signs: vec![dir.join("app")],
        }
    }

    fn with_dir<T>(f: impl FnOnce(&Path) -> T) -> T {
        let _g = TEST_HOME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("hearth-apps-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("home/bin")).unwrap();
        // A stand-in hearth-mcp, so install() has something to keep.
        fs::write(dir.join("home/bin/hearth-mcp"), "").unwrap();
        // SAFETY: tests that set these hold TEST_HOME_LOCK.
        unsafe {
            std::env::set_var("HEARTH_HOME", dir.join("home"));
            std::env::set_var("HEARTH_MCP_BIN", dir.join("missing"));
        }
        let out = f(&dir);
        unsafe { std::env::remove_var("HEARTH_MCP_BIN") };
        let _ = fs::remove_dir_all(&dir);
        out
    }

    #[test]
    fn adds_and_removes_entries_and_keeps_the_rest() {
        with_dir(|dir| {
            let app = test_app(dir, Shape::McpServers);
            fs::create_dir_all(dir.join("app")).unwrap();
            fs::write(
                &app.config,
                r#"{"theme": "dark", "mcpServers": {"mine": {"command": "x"}}}"#,
            )
            .unwrap();

            set_entry(&app, CONTEXT_ENTRY, Some(&["context"])).unwrap();
            let v: Value = serde_json::from_str(&fs::read_to_string(&app.config).unwrap()).unwrap();
            assert_eq!(v["theme"], "dark");
            assert_eq!(v["mcpServers"]["mine"]["command"], "x");
            assert_eq!(v["mcpServers"][CONTEXT_ENTRY]["args"], json!(["context"]));
            assert!(
                v["mcpServers"][CONTEXT_ENTRY]["command"]
                    .as_str()
                    .unwrap()
                    .ends_with("bin/hearth-mcp")
            );
            // Hearth isn't in ~/Hearth here, so the app is told where it is.
            assert!(v["mcpServers"][CONTEXT_ENTRY]["env"]["HEARTH_HOME"].is_string());
            assert!(has_entry(&app, CONTEXT_ENTRY));
            assert_eq!(fs::read_dir(dir.join("home/backups")).unwrap().count(), 1);

            set_entry(&app, CONTEXT_ENTRY, None).unwrap();
            let v: Value = serde_json::from_str(&fs::read_to_string(&app.config).unwrap()).unwrap();
            assert!(v["mcpServers"].get(CONTEXT_ENTRY).is_none());
            assert_eq!(v["mcpServers"]["mine"]["command"], "x");
        });
    }

    #[test]
    fn creates_a_missing_file_and_uses_the_vscode_shape() {
        with_dir(|dir| {
            let app = test_app(dir, Shape::VsCode);
            set_entry(&app, "hearth-notion", Some(&["serve", "notion"])).unwrap();
            let v: Value = serde_json::from_str(&fs::read_to_string(&app.config).unwrap()).unwrap();
            assert_eq!(v["servers"]["hearth-notion"]["type"], "stdio");
            assert_eq!(v["servers"]["hearth-notion"]["args"], json!(["serve", "notion"]));
        });
    }

    #[test]
    fn leaves_files_with_comments_alone() {
        with_dir(|dir| {
            let app = test_app(dir, Shape::McpServers);
            fs::create_dir_all(dir.join("app")).unwrap();
            let text = "{\n  // mine\n  \"mcpServers\": {}\n}\n";
            fs::write(&app.config, text).unwrap();
            assert!(set_entry(&app, CONTEXT_ENTRY, Some(&["context"])).is_err());
            assert_eq!(fs::read_to_string(&app.config).unwrap(), text);
        });
    }
}
