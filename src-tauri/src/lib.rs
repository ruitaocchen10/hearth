mod agents;
mod memory;

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Mutex;

/// Files backed up during this run of the app, so each is backed up only once.
#[derive(Default)]
struct BackedUp(Mutex<HashSet<PathBuf>>);

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct MemoryFile {
    path: String,
    content: String,
}

#[tauri::command]
fn read_memory() -> Result<MemoryFile, String> {
    let content = memory::read_memory().map_err(|e| format!("Could not read memory.md: {e}"))?;
    Ok(MemoryFile { path: memory::memory_path().display().to_string(), content })
}

#[tauri::command]
fn save_memory(content: String) -> Result<(), String> {
    memory::write_memory(&content).map_err(|e| format!("Could not save memory.md: {e}"))
}

#[tauri::command]
fn sync_memory(state: tauri::State<BackedUp>) -> Result<Vec<memory::SyncResult>, String> {
    let content = memory::read_memory().map_err(|e| format!("Could not read memory.md: {e}"))?;
    if content.trim() == memory::TEMPLATE.trim() {
        // Don't copy a page of blanks into every agent.
        return Err("Fill in memory.md before syncing it.".into());
    }
    let mut backed_up = state.0.lock().map_err(|_| "Sync is busy, try again".to_string())?;
    Ok(memory::sync_all(&content, &memory::sync_targets(), &mut backed_up))
}

#[tauri::command]
fn agent_status() -> Vec<agents::AgentStatus> {
    agents::detect()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(BackedUp::default())
        .invoke_handler(tauri::generate_handler![read_memory, save_memory, sync_memory, agent_status])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
